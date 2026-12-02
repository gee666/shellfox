//! The first start of a new version is the update's health check: a ready
//! host proves it, and a failed start rolls back to the version it replaced.
use super::{
    check, current,
    feed::Feed,
    journal::{self, Journal, Kept, Phase},
    platform::{Package, Platform, Prepared},
};
use anyhow::{Context, Result};
use shellfox_service::startup_error::StartupError;
use std::path::Path;

/// Written before the installer runs, so the new version knows to prove itself.
pub(super) fn record(desktop_dir: &Path, prepared: &Prepared) -> Result<()> {
    journal::save(
        desktop_dir,
        &Journal {
            from: current(),
            to: prepared.version().clone(),
            phase: Phase::Installing,
            reason: None,
            backup: prepared.backup(),
            package: prepared.previous().cloned(),
            attempts: 0,
        },
    )
}

/// Windows keeps a rolled-back version installed beside the previous one.
/// Its starts go to the previous version until `shellfox update --resume`.
/// Returns true when the start was forwarded, with this process's arguments.
pub(crate) fn forward(desktop_dir: &Path) -> bool {
    let Some(journal) =
        journal::load(desktop_dir).filter(|j| j.phase == Phase::RolledBack && j.to == current())
    else {
        return false;
    };
    let Some(previous) = Platform::detect().previous_executable(&journal) else {
        return false;
    };
    std::process::Command::new(previous)
        .args(std::env::args_os().skip(1))
        .spawn()
        .inspect_err(|error| eprintln!("Could not start Shellfox {}: {error}", journal.from))
        .is_ok()
}

/// The host is ready.
pub(crate) fn started(desktop_dir: &Path) {
    let current = current();
    let Some(mut journal) = journal::load(desktop_dir) else {
        return;
    };
    // Either version runs from an installed package now.
    let _ = std::fs::remove_dir_all(super::previous::directory(desktop_dir));
    if journal.restored(&current) {
        // The failed version waited in the backup; keep only why it failed.
        if journal
            .backup
            .take()
            .is_some_and(|backup| remove_backup(&backup))
        {
            let _ = journal::save(desktop_dir, &journal);
        }
        return;
    }
    if journal.unproven(&current) {
        if let Some(backup) = &journal.backup {
            remove_backup(backup);
        }
        let _ = std::fs::remove_dir_all(check::downloads(desktop_dir));
    }
    // Proven, or about a version that is no longer either side of this one.
    journal::clear(desktop_dir);
}

/// Shows a startup failure. The failed first start of an update rolls back
/// and says so instead of the generic startup error.
pub(crate) fn report(desktop_dir: &Path, error: &anyhow::Error) {
    let notice = roll_back_failed_start(desktop_dir, error, |journal, reason| {
        rollback(desktop_dir, journal, reason, true)
    });
    match notice {
        Some(text) => crate::native_dialog::alert(&text),
        None => crate::desktop_errors::startup(error),
    }
}

/// The notice for a failed first start, after `restore` ran; None when the
/// failure is not this update's to handle.
fn roll_back_failed_start(
    desktop_dir: &Path,
    error: &anyhow::Error,
    restore: impl FnOnce(&Journal, &str) -> Result<()>,
) -> Option<String> {
    let journal = journal::load(desktop_dir)?;
    if journal.restored(&current())
        && matches!(
            StartupError::find(error),
            Some(StartupError::StorageNewer { .. })
        )
    {
        return Some(format!(
            "Shellfox {} already upgraded your data, so {} cannot open it.\n\nTo install {} again, run: shellfox update --resume",
            journal.to, journal.from, journal.to
        ));
    }
    if !journal.unproven(&current()) {
        return None;
    }
    // None: fixable in place. The startup error's own recovery applies, and
    // the update stays pending until a start succeeds. That start explained
    // itself, so it is not one of `first_start`'s silent attempts.
    let Some(reason) = rollback_reason(error) else {
        super::first_start::explained(desktop_dir);
        return None;
    };
    Some(notice(&journal, &reason, restore(&journal, &reason)))
}

/// What the user reads after a rollback of `journal.to` for `reason`.
pub(super) fn notice(journal: &Journal, reason: &str, restored: Result<()>) -> String {
    let headline = format!("Shellfox {} could not start: {reason}", journal.to);
    match restored {
        Ok(()) => format!(
            "{headline}\n\nGoing back to Shellfox {}. Retry the update from the sidebar later.",
            journal.from
        ),
        Err(failure) => format!(
            "{headline}\n\nGoing back to Shellfox {} failed: {failure:#}\nRun: shellfox update --rollback",
            journal.from
        ),
    }
}

/// None when rolling back would not help: the error has an in-place fix
/// (a typed recoverable startup error), another Shellfox is still open, or
/// the user chose Quit at the data folder question.
fn rollback_reason(error: &anyhow::Error) -> Option<String> {
    if error.chain().any(|cause| {
        cause.is::<shellfox_service::local::OtherBuildRunning>()
            || cause.is::<crate::data_repair::Declined>()
    }) {
        return None;
    }
    match StartupError::find(error) {
        Some(typed) if typed.recoverable() => None,
        Some(typed) => Some(typed.message()),
        None => Some(error.to_string()),
    }
}

/// Restores the previous version and records why.
pub(super) fn rollback(
    desktop_dir: &Path,
    journal: &Journal,
    reason: &str,
    relaunch: bool,
) -> Result<()> {
    let platform = Platform::detect();
    let package = if platform.restore_needs_package() {
        Some(previous_package(&platform, journal, desktop_dir)?)
    } else {
        None
    };
    platform.restore(journal, package, relaunch)?;
    journal::save(
        desktop_dir,
        &Journal {
            phase: Phase::RolledBack,
            reason: Some(reason.to_owned()),
            attempts: 0,
            ..journal.clone()
        },
    )
}

/// Linux: the package the update kept, or, when there is none, the release's
/// package downloaded again.
fn previous_package(platform: &Platform, journal: &Journal, desktop_dir: &Path) -> Result<Package> {
    let work = || {
        tempfile::Builder::new()
            .prefix("shellfox-update-")
            .tempdir()
    };
    if let Some(kept) = journal
        .package
        .as_ref()
        .filter(|kept| super::previous::verified(kept))
    {
        return Ok(Package {
            kept: kept.clone(),
            work: work()?,
        });
    }
    let version = &journal.from;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let feed = Feed::new()?;
    runtime.block_on(async {
        let release = feed
            .tagged(version, |v| platform.asset_name(v))
            .await
            .with_context(|| {
                format!("could not find the Shellfox {version} release. Check your connection")
            })?;
        let asset = release
            .asset
            .with_context(|| format!("release {version} has no verified package"))?;
        let file = check::download(&feed, &asset, desktop_dir, |_| {}).await?;
        let kept = Kept {
            file,
            size: asset.size,
            sha256: asset.sha256,
        };
        Ok(Package {
            kept,
            work: work()?,
        })
    })
}

/// Removes a macOS update stage holding a backup bundle. Nothing else.
fn remove_backup(backup: &Path) -> bool {
    let Some(stage) = backup.parent().filter(|stage| {
        stage
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".Shellfox-update-"))
    }) else {
        return false;
    };
    std::fs::remove_dir_all(stage).is_ok()
}

#[cfg(test)]
#[path = "after_update_tests.rs"]
mod tests;
