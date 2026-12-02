//! `shellfox update` for headless packages. Same flow and JSON as 0.9.x:
//! verify the latest stable release asset, install it beside the anchor, then
//! select it for future launches. Running hosts are never touched; the first
//! `host run` of the new version proves it (see `headless_health`).
use crate::{
    headless_health::{self as health, Phase, State},
    headless_layout::{self as layout, arch, platform, root_name, same},
    headless_package as package,
    headless_release::{self as release, RELEASES},
    node_args::UpdateMode,
    output::CliError,
};
use anyhow::{ensure, Context, Result};
use semver::Version;
use serde::Serialize;
use shellfox_service::update_download::Failure;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateResult {
    pub current: String,
    pub latest: Option<String>,
    pub available: bool,
    pub phase: &'static str,
    pub installation: Option<PathBuf>,
    pub restart_required: bool,
    pub message: String,
}

/// `update --rollback` must work even when the selected version cannot
/// start, so the original installation runs it instead of forwarding it.
pub fn runs_in_place(arguments: &[std::ffi::OsString]) -> bool {
    let words: Vec<_> = arguments.iter().filter(|a| *a != "--json").collect();
    matches!(words.as_slice(), [update, flag] if *update == "update" && *flag == "--rollback")
}

pub async fn run(mode: UpdateMode) -> Result<UpdateResult> {
    let current = env!("SHELLFOX_VERSION");
    let root = layout::current_root().ok_or_else(|| {
        CliError::coded("UNSUPPORTED", "Headless updates require an extracted headless release package. Desktop installs use their own updater.", false)
    })?;
    let anchor = layout::anchor(&root)?;
    if mode == UpdateMode::Rollback {
        let version = health::rollback(&anchor, "rolled back with shellfox update --rollback")
            .map_err(|cause| {
                CliError::coded(
                    "UPDATE_FAILED",
                    format!("Could not go back to the previous version. {cause:#}"),
                    true,
                )
            })?;
        let mut done = result(current, None, "rolledBack", &format!("Shellfox {version} is selected again. Restart the host through its startup manager, or run host stop --yes and host run. To try the update again, run: shellfox update --resume"));
        done.restart_required = true;
        return Ok(done);
    }
    package::validate(&root, current, platform(), arch())?;
    let rolled_back = health::load(&anchor).filter(|s| s.phase == Phase::RolledBack);
    if mode == UpdateMode::Resume {
        if let Some(state) = &rolled_back {
            if let Ok(installation) = reselect(&anchor, state) {
                let mut found = result(current, Some(state.to.clone()), "installed", &format!("Shellfox {} is selected again. Restart the host to try it; a failed start goes back on its own.", state.to));
                found.installation = Some(installation);
                found.restart_required = true;
                return Ok(found);
            }
            health::clear(&anchor);
        }
    }
    let latest = release::latest().await.map_err(|cause| {
        CliError::coded("UPDATE_FAILED", format!("Could not check the latest Shellfox release. {cause:#} Check your connection or see {RELEASES}"), true)
    })?;
    let Some((version, asset)) = latest else {
        return Ok(result(
            current,
            None,
            "current",
            "No published Shellfox release yet.",
        ));
    };
    let available = version > Version::parse(current)?;
    let latest = version.to_string();
    if !available {
        return Ok(result(
            current,
            Some(latest),
            "current",
            &format!("Shellfox is up to date ({current})."),
        ));
    }
    let asset = asset.ok_or_else(|| {
        CliError::coded("UNSUPPORTED", format!("Release {latest} has no unique, SHA-256-verified headless archive for {}/{}. See {RELEASES}", platform(), arch()), false)
    })?;
    let skipped = rolled_back.filter(|state| state.to == latest).map(|state| {
        format!(
            "Shellfox {latest} was rolled back: {}. Run shellfox update --resume to try it again.",
            state.reason.as_deref().unwrap_or("its host did not start")
        )
    });
    let mut found = result(current, Some(latest.clone()), "available", skipped.as_deref().unwrap_or(&format!("Shellfox {latest} is available. Run shellfox update to install it for future launches.")));
    if mode == UpdateMode::Check {
        return Ok(found);
    }
    if let Some(skipped) = skipped {
        return Err(CliError::coded("UPDATE_ROLLED_BACK", skipped, false));
    }
    let fetch = || release::download(&asset, &anchor, &latest);
    let installation = install(&root, &anchor, &latest, fetch, probe)
        .await
        .map_err(|cause| {
            let hint = Failure::of(&cause).message();
            CliError::coded("UPDATE_FAILED", format!("Could not install the headless update. {cause:#} {hint} The active version and running hosts were not changed. Run: shellfox update --resume"), true)
        })?;
    let _ = std::fs::remove_dir_all(anchor.join(release::DOWNLOADS));
    found.phase = "installed";
    found.restart_required = true;
    found.message = format!(
        "Shellfox {latest} installed for future launches. Keep using the original launcher and service paths at {}. The running host and its terminals are unchanged. Restart the host through its startup manager, or run host stop --yes and host run with the same --user-data. If the new host does not start, Shellfox {current} is selected again. Keep both {} and {}.",
        anchor.display(), anchor.display(), installation.display()
    );
    found.installation = Some(installation);
    Ok(found)
}

fn result(
    current: &str,
    latest: Option<String>,
    phase: &'static str,
    message: &str,
) -> UpdateResult {
    UpdateResult {
        current: current.into(),
        available: phase == "available",
        latest,
        phase,
        installation: None,
        restart_required: false,
        message: message.into(),
    }
}

/// Selects a rolled-back version again, if it is still intact.
fn reselect(anchor: &Path, state: &State) -> Result<PathBuf> {
    let installation = layout::normalize(&state.installation);
    package::validate(&installation, &state.to, platform(), arch())?;
    health::save(
        anchor,
        &State {
            phase: Phase::Installing,
            reason: None,
            attempts: 0,
            ..state.clone()
        },
    )?;
    layout::select(anchor, Some(&installation))?;
    Ok(installation)
}

/// The new CLI runs and reports the version it should be.
fn probe(installation: &Path, version: &str) -> Result<()> {
    let cli = installation.join("bin").join(layout::exe("shellfox-cli"));
    let mut child = shellfox_terminal::process::hidden_command(&cli)
        .args(["--version", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .with_context(|| format!("The new version does not run: {}", cli.display()))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while child.try_wait()?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            anyhow::bail!("The new version did not answer within 30 seconds.");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child.wait_with_output()?;
    let reported: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    ensure!(
        output.status.success() && reported["value"] == version,
        "The new version does not run on this machine."
    );
    Ok(())
}

/// Stage, verify, probe and select one version. Failures leave the pointer
/// unchanged and keep a verified download for the next attempt.
pub async fn install<F, Fut>(
    root: &Path,
    anchor: &Path,
    version: &str,
    fetch: F,
    probe: impl FnOnce(&Path, &str) -> Result<()>,
) -> Result<PathBuf>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<PathBuf>>,
{
    let lock = anchor.join("headless-update.lock");
    layout::write_private(&lock, b"", false).map_err(|_| {
        anyhow::anyhow!("Headless update is locked or this installation is not writable. If no update is running, remove {} and retry.", lock.display())
    })?;
    let staged = async {
        ensure!(
            layout::active(root)?.is_none(),
            "Another update was activated during this check. Run shellfox update again."
        );
        let archive = fetch().await?;
        let parent = anchor
            .parent()
            .context("Installation has no parent directory")?;
        let work = tempfile::Builder::new()
            .prefix(&format!(
                "shellfox-headless-{version}-{}-{}-",
                platform(),
                arch()
            ))
            .rand_bytes(6)
            .tempdir_in(parent)?;
        let installed = (|| {
            let destination = work.path().join("installation");
            std::fs::create_dir(&destination)?;
            let installation = package::extract(&archive, &destination, &root_name())?;
            package::validate(&installation, version, platform(), arch())?;
            probe(&installation, version)?;
            let installation = layout::normalize(&installation);
            health::save(
                anchor,
                &State {
                    from: env!("SHELLFOX_VERSION").into(),
                    to: version.into(),
                    previous: (!same(root, anchor)).then(|| root.to_owned()),
                    installation: installation.clone(),
                    phase: Phase::Installing,
                    reason: None,
                    attempts: 0,
                },
            )?;
            layout::activate(anchor, &installation).inspect_err(|_| health::clear(anchor))?;
            anyhow::Ok(installation)
        })();
        match installed {
            Ok(installation) => {
                let _ = work.keep();
                Ok(installation)
            }
            Err(error) => {
                let path = work.path().to_owned();
                match work.close() {
                    Ok(()) => Err(error),
                    Err(_) => Err(error.context(format!(
                        "Remove incomplete staging files at {} before retrying.",
                        path.display()
                    ))),
                }
            }
        }
    }
    .await;
    let _ = std::fs::remove_file(&lock);
    staged
}

#[cfg(test)]
#[path = "headless_update_tests.rs"]
mod tests;
