//! A running host this launch did not expect: another build's, which is
//! replaced, or this build's, stopped before an update goes back.
use super::recorded;
use crate::{host_client::HostEndpointConfig, options::Options};
use anyhow::{Context, Result};
use shellfox_service::local::{LocalClient, OtherBuildRunning};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
enum Stale {
    Attach,
    Replace,
    Ask,
}
/// Only a desktop-started host of this exact build is attached. An idle one of
/// another build is replaced. One with shells or a window is replaced only if
/// the user agrees: its shells are unreachable from this build, so leaving it
/// would keep them running unseen.
fn stale(
    desktop_owned: bool,
    same_build: bool,
    desktop_registered: bool,
    terminals: usize,
) -> Stale {
    match (desktop_owned, same_build) {
        (false, _) | (true, true) => Stale::Attach,
        (true, false) if !desktop_registered && terminals == 0 => Stale::Replace,
        (true, false) => Stale::Ask,
    }
}

pub(super) enum StaleOutcome {
    Attach,
    Replaced,
    Declined,
}
fn stale_question(terminals: usize) -> (String, &'static str) {
    match terminals {
        0 => (
            "Shellfox was updated. The previous version is still open.".into(),
            "Close it and continue",
        ),
        1 => (
            "Shellfox was updated. 1 terminal is still running in the previous version.".into(),
            "Stop it and continue",
        ),
        n => (
            format!(
                "Shellfox was updated. {n} terminals are still running in the previous version."
            ),
            "Stop them and continue",
        ),
    }
}

pub(super) fn stale_host(
    runtime: &tokio::runtime::Runtime,
    options: &Options,
    running: &crate::host_process::Running,
) -> Result<StaleOutcome> {
    let route = running.route;
    let desktop_owned = options.owned_host || recorded(options, route);
    let same_build = route.build == crate::host_process::expected_build();
    let terminals = if desktop_owned && !same_build {
        runtime.block_on(terminal_count(&running.client))?
    } else {
        0
    };
    match stale(
        desktop_owned,
        same_build,
        route.desktop_registered,
        terminals,
    ) {
        Stale::Attach => Ok(StaleOutcome::Attach),
        Stale::Ask if options.ui_acceptance => Err(OtherBuildRunning.into()),
        Stale::Ask => {
            let (question, accept) = stale_question(terminals);
            match crate::native_dialog::confirm(&question, accept, "Quit") {
                Some(true) => replace(runtime, running),
                Some(false) => Ok(StaleOutcome::Declined),
                None => Err(OtherBuildRunning.into()),
            }
        }
        Stale::Replace => replace(runtime, running),
    }
}

/// Stops another build's host, ending its shells, and waits until it is gone.
fn replace(
    runtime: &tokio::runtime::Runtime,
    running: &crate::host_process::Running,
) -> Result<StaleOutcome> {
    runtime.block_on(async {
        running
            .client
            .execute(shellfox_service::local_api::LocalApiRequest::Stop {})
            .await?;
        tokio::time::timeout(Duration::from_secs(30), running.client.closed())
            .await
            .context("The running Shellfox host did not stop")?;
        anyhow::Ok(())
    })?;
    Ok(StaleOutcome::Replaced)
}

async fn terminal_count(client: &LocalClient) -> Result<usize> {
    match client
        .request(&shellfox_service::local::DesktopRequest::Status)
        .await?
    {
        shellfox_service::local::DesktopReply::Status(status) => Ok(status.active_terminals),
        _ => anyhow::bail!("Host returned an invalid status response."),
    }
}

/// Stops this build's host before an update goes back, as `replace` stops
/// another build's. False when the user keeps its terminals running.
pub(super) fn stop_for_rollback(
    runtime: &tokio::runtime::Runtime,
    config: &HostEndpointConfig,
) -> Result<bool> {
    let Some(running) = crate::host_process::find_running(runtime, config)? else {
        return Ok(true);
    };
    let terminals = runtime.block_on(terminal_count(&running.client))?;
    if terminals > 0 {
        let question = format!(
            "Shellfox keeps closing unexpectedly and goes back to the previous version. {terminals} terminal(s) still run in this version."
        );
        if crate::native_dialog::confirm(&question, "Stop them and go back", "Keep running")
            != Some(true)
        {
            return Ok(false);
        }
    }
    replace(runtime, &running)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_desktop_host_of_this_build_is_attached() {
        assert_eq!(stale(true, true, true, 3), Stale::Attach);
        assert_eq!(
            stale(false, false, false, 3),
            Stale::Attach,
            "a `host run` host"
        );
        assert_eq!(stale(true, false, false, 0), Stale::Replace);
        assert_eq!(stale(true, false, false, 1), Stale::Ask);
        assert_eq!(stale(true, false, true, 0), Stale::Ask);
    }
    #[test]
    fn the_stale_question_counts_the_terminals() {
        assert_eq!(
            stale_question(2),
            (
                "Shellfox was updated. 2 terminals are still running in the previous version."
                    .into(),
                "Stop them and continue"
            )
        );
        assert_eq!(stale_question(1).1, "Stop it and continue");
        assert_eq!(stale_question(0).1, "Close it and continue");
    }
}
