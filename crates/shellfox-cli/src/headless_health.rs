//! The first `host run` of a headless update is its health check. A ready
//! host proves the version; a host that fails to start selects the version
//! it replaced again, so a service manager's next restart runs that one.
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
}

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

/// The host reported ready.
pub fn host_ready() {
    if let Some((anchor, _)) = unproven() {
        clear(&anchor);
    }
}

/// `host run` ended. A failed first start of an update rolls back, unless
/// the error has an in-place fix that the previous version would hit too.
pub fn host_run_result(result: Result<i32>) -> Result<i32> {
    if let Err(error) = &result {
        if let Some((anchor, state)) = unproven() {
            eprintln!("{}", failed_start(&anchor, &state, error));
        }
    }
    result
}

fn failed_start(anchor: &Path, state: &State, error: &anyhow::Error) -> String {
    let reason = match StartupError::find(error) {
        Some(typed) if typed.recoverable() => {
            return format!(
                "Shellfox {} stays selected: fix the problem above and start the host again.",
                state.to
            );
        }
        Some(typed) => typed.message(),
        None => error.to_string(),
    };
    let headline = format!("Shellfox {} could not start the host: {reason}", state.to);
    match rollback(anchor, &reason) {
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
