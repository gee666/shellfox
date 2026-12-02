//! The first `host run` of a headless update is its health check. A ready
//! host proves the version; a host that fails to start selects the version
//! it replaced again, so a service manager's next restart runs that one.
//!
//! A run that crashes or is killed before ready reports nothing, so each run
//! of the unproven version counts an attempt first. After `SILENT_FAILURES`
//! runs that neither became ready nor explained their failure, the next one
//! selects the previous version instead of starting.
//!
//! `<anchor>/headless-update-state.json` records the update until then.
use crate::headless_layout::{self as layout, same};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use shellfox_service::startup_error::StartupError;
use std::path::{Path, PathBuf};

pub const STATE: &str = "headless-update-state.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Installing,
    RolledBack,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct State {
    pub from: String,
    pub to: String,
    /// The version to go back to; None is the anchor's own version.
    pub previous: Option<PathBuf>,
    pub installation: PathBuf,
    pub phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempts: u32,
}
fn is_zero(value: &u32) -> bool {
    *value == 0
}

const SILENT_FAILURES: u32 = 2;
const CLOSED: &str = "the new version closed unexpectedly";

pub fn load(anchor: &Path) -> Option<State> {
    let bytes = layout::read_small(&anchor.join(STATE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}
pub fn save(anchor: &Path, state: &State) -> Result<()> {
    let temporary = anchor.join(format!("{STATE}.{}", uuid::Uuid::new_v4()));
    let written = layout::write_private(&temporary, &serde_json::to_vec(state)?, true)
        .and_then(|()| Ok(std::fs::rename(&temporary, anchor.join(STATE))?));
    let _ = std::fs::remove_file(&temporary);
    written
}
pub fn clear(anchor: &Path) {
    let _ = std::fs::remove_file(anchor.join(STATE));
}

/// Selects the version the last update replaced, or the anchor's own one
/// when nothing records it, and keeps why.
pub fn rollback(anchor: &Path, reason: &str) -> Result<String> {
    let state = load(anchor);
    let previous = state.as_ref().and_then(|s| s.previous.clone());
    layout::select(anchor, previous.as_deref()).context("Could not select the previous version")?;
    let restored = match previous {
        Some(path) => layout::read_build(&path)?.version,
        None => layout::read_build(anchor)?.version,
    };
    if let Some(state) = state {
        save(
            anchor,
            &State {
                phase: Phase::RolledBack,
                reason: Some(reason.to_owned()),
                attempts: 0,
                ..state
            },
        )?;
    }
    Ok(restored)
}

/// This process's package and its update, when it is the unproven version.
fn unproven() -> Option<(PathBuf, State)> {
    let root = layout::current_root()?;
    let anchor = layout::anchor(&root).ok()?;
    let state = load(&anchor)?;
    (state.phase == Phase::Installing
        && state.to == env!("SHELLFOX_VERSION")
        && same(&layout::normalize(&state.installation), &root))
    .then_some((anchor, state))
}

/// Counts a `host run` of the unproven version before it starts. Once earlier
/// runs used up `SILENT_FAILURES`, a host of this data directory that still
/// answers is stopped, the previous version is selected, and the returned
/// error ends this run.
pub fn host_starting(target: &crate::node_run::Target) -> Result<()> {
    let Some((anchor, state)) = unproven() else {
        return Ok(());
    };
    counted(&anchor, state, || stop_host(target))
}
fn counted(anchor: &Path, mut state: State, stop: impl FnOnce() -> Result<()>) -> Result<()> {
    if state.attempts < SILENT_FAILURES {
        state.attempts += 1;
        if let Err(error) = save(anchor, &state) {
            eprintln!("Could not count the update's start attempt: {error:#}");
        }
        return Ok(());
    }
    stop().context("Could not stop the running host before going back")?;
    anyhow::bail!("{}", roll_back(anchor, &state, CLOSED))
}
fn stop_host(target: &crate::node_run::Target) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let Ok(client) = target.connect().await else {
            return Ok(());
        };
        client
            .execute(shellfox_service::local_api::LocalApiRequest::Stop {})
            .await?;
        tokio::time::timeout(std::time::Duration::from_secs(30), client.closed())
            .await
            .context("The running host did not stop")?;
        Ok(())
    })
}

/// The host reported ready.
pub fn host_ready() {
    if let Some((anchor, _)) = unproven() {
        clear(&anchor);
    }
}

/// `host run` ended. A failed first start of an update rolls back, unless
/// the error has an in-place fix that the previous version would hit too.
pub fn host_run_result(result: Result<i32>) -> Result<i32> {
    if let Some((anchor, state)) = unproven() {
        if let Some(notice) = ended(&anchor, &state, &result) {
            eprintln!("{notice}");
        }
    }
    result
}

/// A run of the unproven version that ended before ready, with its notice.
fn ended(anchor: &Path, state: &State, result: &Result<i32>) -> Option<String> {
    match result {
        // Ctrl+C, a signal or a service stop before ready, like Quit.
        Ok(_) => {
            explained(anchor, state);
            None
        }
        Err(error) => Some(failed_start(anchor, state, error)),
    }
}

/// The run ended in a way it explained or was asked to, not silently.
fn explained(anchor: &Path, state: &State) {
    let _ = save(
        anchor,
        &State {
            attempts: 0,
            ..state.clone()
        },
    );
}

fn failed_start(anchor: &Path, state: &State, error: &anyhow::Error) -> String {
    let reason = match StartupError::find(error) {
        Some(typed) if typed.recoverable() => {
            explained(anchor, state);
            return format!(
                "Shellfox {} stays selected: fix the problem above and start the host again.",
                state.to
            );
        }
        Some(typed) => typed.message(),
        None => error.to_string(),
    };
    roll_back(anchor, state, &reason)
}

fn roll_back(anchor: &Path, state: &State, reason: &str) -> String {
    let headline = format!("Shellfox {} could not start the host: {reason}", state.to);
    match rollback(anchor, reason) {
        Ok(version) => format!(
            "{headline}\nShellfox {version} is selected again. Start the host again (a startup manager does this itself).\nTo try {} again, run: shellfox update --resume",
            state.to
        ),
        Err(failure) => format!(
            "{headline}\nGoing back failed: {failure:#}\nRun: shellfox update --rollback"
        ),
    }
}

#[cfg(test)]
#[path = "headless_health_tests.rs"]
mod tests;
