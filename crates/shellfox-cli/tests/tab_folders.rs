//! A tab saves the folder its shell moved to, so after a host restart it opens
//! there again. A saved folder that is gone opens the session's folder.
#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "../../test_dev_helper.rs"]
mod dev_helper;
#[path = "support/fixture.rs"]
mod fixture;
mod support;

use anyhow::{bail, ensure, Context, Result};
use fixture::Fixture;
use shellfox_service::{
    local::LocalClient,
    local_api::{LocalApiRequest, LocalApiResponse},
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[test]
fn restarted_tabs_open_in_the_folder_their_shell_was_in() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let mut host = Fixture::start(helper.clone(), digest)?;
    let result = run(&mut host, &helper, digest);
    let stopped = host.stop();
    result?;
    stopped
}

fn profile() -> &'static str {
    if cfg!(windows) {
        "windows-powershell"
    } else if cfg!(target_os = "macos") {
        "zsh"
    } else {
        "bash"
    }
}

fn quote(path: &Path) -> String {
    let path = path.display().to_string();
    if cfg!(windows) {
        format!("'{}'", path.replace('\'', "''"))
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

fn add_tab(host: &Fixture, session: &str) -> Result<String> {
    let created = host.json(&[
        "terminals",
        "create",
        session,
        "--profile",
        profile(),
        "--json",
    ])?;
    Ok(created["tabs"]
        .as_array()
        .and_then(|tabs| tabs.last())
        .and_then(|tab| tab["id"].as_str())
        .context("tab id")?
        .to_owned())
}

fn saved_folder(host: &Fixture, session: &str, tab: &str) -> Result<Option<String>> {
    let tabs = host.json(&["terminals", "list", session, "--json"])?;
    Ok(tabs
        .as_array()
        .and_then(|tabs| tabs.iter().find(|item| item["id"] == tab))
        .and_then(|item| item["cwd"].as_str())
        .map(str::to_owned))
}

fn same_folder(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// Waits until the tab's saved folder is `folder`, or fails at the deadline.
fn wait_saved(host: &Fixture, session: &str, tab: &str, folder: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let saved = saved_folder(host, session, tab)?;
        if saved
            .as_deref()
            .is_some_and(|saved| same_folder(Path::new(saved), folder))
        {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "The tab saved {saved:?}, not {}.",
            folder.display()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn run(host: &mut Fixture, helper: &Path, digest: [u8; 32]) -> Result<()> {
    let root = host.scratch.path().join("work");
    let kept = root.join("kept folder");
    let gone = root.join("gone");
    std::fs::create_dir_all(&kept)?;
    std::fs::create_dir_all(&gone)?;
    let root_text = root.display().to_string();
    let session = host.json(&["session", "create", &root_text, "--json"])?;
    let session = session["id"].as_str().context("session id")?.to_owned();
    let tabs = [add_tab(host, &session)?, add_tab(host, &session)?];
    // A tab created from the CLI starts at once; nothing controls it yet.
    for (tab, folder) in tabs.iter().zip([&kept, &gone]) {
        let line = format!("cd {}\r", quote(folder));
        let deadline = Instant::now() + Duration::from_secs(60);
        while host.reply(&["terminals", "write", tab, &line, "--json"])?.0 != 0 {
            ensure!(Instant::now() < deadline, "The shell never took input.");
            std::thread::sleep(Duration::from_millis(200));
        }
        wait_saved(host, &session, tab, folder)?;
    }
    std::fs::remove_dir(&gone)?;
    host.restart()?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    for (index, (tab, expected)) in tabs.iter().zip([&kept, &root]).enumerate() {
        let out = host.scratch.path().join(format!("pwd-{index}.txt"));
        let started = runtime.block_on(print_folder(host, helper, digest, tab, &out))?;
        ensure!(
            same_folder(&started, expected),
            "Tab {index} opened in {}, not {}.",
            started.display(),
            expected.display()
        );
    }
    Ok(())
}

/// Starts the restored tab by attaching, as the desktop does when it is
/// selected, and has its shell write its folder to `out`.
async fn print_folder(
    host: &Fixture,
    helper: &Path,
    digest: [u8; 32],
    tab: &str,
    out: &Path,
) -> Result<PathBuf> {
    let client = LocalClient::connect(&host.data, helper, digest).await?;
    let tab_id = tab.parse()?;
    let attachment = match client
        .execute(LocalApiRequest::Attach {
            tab: tab_id,
            takeover: false,
        })
        .await?
    {
        LocalApiResponse::Attachment(attachment) => attachment,
        _ => bail!("Unexpected attach response."),
    };
    let command = if cfg!(windows) {
        format!(
            "(Get-Location).ProviderPath | Set-Content -Encoding utf8 -LiteralPath {}\r",
            quote(out)
        )
    } else {
        format!("pwd -P > {}\r", quote(out))
    };
    client
        .execute(LocalApiRequest::Input {
            tab: tab_id,
            attachment: attachment.clone(),
            bytes: command.into_bytes(),
        })
        .await?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let folder = loop {
        let text = std::fs::read_to_string(out).unwrap_or_default();
        let text = text.trim_start_matches('\u{feff}').trim();
        if !text.is_empty() {
            break PathBuf::from(text);
        }
        ensure!(
            Instant::now() < deadline,
            "The restored tab never ran the command."
        );
        // Keep the terminal's output drained while the shell runs.
        let _ = client
            .execute(LocalApiRequest::Poll {
                tab: tab_id,
                attachment: attachment.clone(),
            })
            .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let _ = client.disconnect().await;
    Ok(folder)
}
