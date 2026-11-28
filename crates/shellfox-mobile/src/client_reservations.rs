//! Result space an operation reserves from the client's 32 MiB event budget.
//!
//! Replies whose protocol limits bound them reserve exactly that bound. Reads
//! whose only bound is the 8 MiB response start with a smaller tier and, if the
//! result overflows it, run once more with the full reservation. Mutations
//! with no tighter bound reserve the full response, since they never re-run.
use super::runtime::{Mobile, Result, CANCELLED, CURRENT, EVENT_BUDGET, PANIC, STALE};
use shellfox_protocol::{
    RemoteCommand, MAX_RESPONSE_BYTES, MESSAGE_UNITS, PATH_UNITS, POLL_EVENTS, UPLOAD_NAME_UNITS,
};
use std::time::Duration;

/// Connection, reset and reattach metadata beside the result.
const ENVELOPE: usize = 64 * 1024;
/// JSON bytes of a validated string: control characters are refused, so a
/// UTF-16 unit takes at most 3 UTF-8 bytes (or 2 for an escaped quote).
const fn text(units: usize) -> usize {
    3 * units + 2
}
/// Fixed-width fields beside the strings: ids, numbers, flags, enum names, a
/// 64-hex revision and a 100-unit MIME type.
const FIELDS: usize = 4 * 1024;
/// A reply with at most one host path and one upload name.
const RECEIPT: usize = text(PATH_UNITS) + text(UPLOAD_NAME_UNITS) + FIELDS;
/// The largest coarse poll event is a terminal error with its message.
/// Terminal output never reaches JavaScript.
const COARSE_EVENT: usize = text(MESSAGE_UNITS) + 1024;
const POLL: usize = POLL_EVENTS * COARSE_EVENT;
/// First try for a read bounded only by the response limit.
const READ: usize = 1024 * 1024;

pub(super) const RECEIPT_RESERVE: usize = RECEIPT + ENVELOPE;
pub(super) const POLL_RESERVE: usize = POLL + ENVELOPE;
pub(super) const FULL_RESERVE: usize = MAX_RESPONSE_BYTES + ENVELOPE;
// Three full reads fit beside a poll and a few receipts, and receipts are
// limited by the 128 live operations rather than by the budget.
const _: () = assert!(3 * FULL_RESERVE + POLL_RESERVE + 4 * RECEIPT_RESERVE <= EVENT_BUDGET);
const _: () = assert!(EVENT_BUDGET / RECEIPT_RESERVE >= 128);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Tier {
    pub reserve: usize,
    /// An idempotent read that may run again with FULL_RESERVE.
    pub retry: bool,
}

pub(super) fn command(command: &RemoteCommand) -> Tier {
    use RemoteCommand as C;
    let (reserve, retry) = match command {
        C::ReadFile(_) | C::ReadFileAsset(_) => (FULL_RESERVE, false),
        C::GetSnapshot(_)
        | C::GetSessionStats(_)
        | C::GetTerminalProfiles(_)
        | C::ListFiles(_)
        | C::ReadFileChunk(_)
        | C::CompleteDirectory(_) => (READ + ENVELOPE, true),
        // A session or settings record can reach the response limit.
        C::CreateSession(_)
        | C::AddTab(_)
        | C::ActivateSession(_)
        | C::RenameSession(_)
        | C::RenameTab(_)
        | C::ReorderTabs(_)
        | C::SetSessionPinned(_)
        | C::SettleSession(_)
        | C::UnsettleSession(_)
        | C::ClearSessionError(_)
        | C::SetSessionEnv(_)
        | C::CloseTab(_)
        | C::SetTerminalEnv(_) => (FULL_RESERVE, false),
        C::GetHomeDirectory(_)
        | C::ResolveDirectory(_)
        | C::CreateDirectory(_)
        | C::DeleteSession(_)
        | C::GetUploadDeleteHours(_)
        | C::SetUploadDeleteHours(_)
        | C::SetVisibleSessions(_)
        | C::AttachTerminal(_)
        | C::TakeTerminalControl(_)
        | C::WriteTerminal(_)
        | C::ResizeTerminal(_)
        | C::AcknowledgeTerminal(_)
        | C::DetachTerminal(_)
        | C::WriteFile(_)
        | C::WriteImageFile(_)
        | C::BeginFileRead(_)
        | C::BeginFileWrite(_)
        | C::WriteFileChunk(_)
        | C::FinishFileWrite(_)
        | C::CancelFileTransfer(_)
        | C::BeginTerminalUpload(_)
        | C::WriteTerminalUpload(_)
        | C::FinishTerminalUpload(_)
        | C::CancelTerminalUpload(_) => (RECEIPT_RESERVE, false),
    };
    Tier { reserve, retry }
}

/// Whether a result leaves room for the envelope within `reserve`.
pub(super) fn fits(result: &serde_json::Value, reserve: usize) -> bool {
    serde_json::to_vec(result).is_ok_and(|bytes| bytes.len() + ENVELOPE <= reserve)
}

/// Swaps the current operation's reservation for a full one, waiting until the
/// budget has room. It gives up its own tier first, so growers never deadlock.
pub(super) async fn grow(mobile: &Mobile) -> Result<()> {
    let operation = CURRENT.try_with(Clone::clone).map_err(|_| STALE)?;
    loop {
        {
            let mut s = mobile.state.lock().map_err(|_| PANIC)?;
            let held = s.operations.get(&operation.id).ok_or(STALE)?.reservation;
            s.reserved_bytes -= held;
            let room = s.event_bytes + s.reserved_bytes + FULL_RESERVE <= EVENT_BUDGET;
            let reserve = if room { FULL_RESERVE } else { 0 };
            s.reserved_bytes += reserve;
            s.operations
                .get_mut(&operation.id)
                .ok_or(STALE)?
                .reservation = reserve;
            if room {
                return Ok(());
            }
        }
        tokio::select! { biased;
            _ = operation.cancel.cancelled() => return Err(CANCELLED),
            _ = tokio::time::sleep(Duration::from_millis(20)) => {}
        }
    }
}

/// Keeps a completion within its reservation: a result too large for it is
/// replaced by a typed failure, and the envelope is kept so recovery still runs.
pub(super) fn bounded(mut event: serde_json::Value, reservation: usize) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(&event).ok()?;
    if bytes.len() <= reservation {
        return Some(bytes);
    }
    event["status"] = 0.into();
    event["result"] = serde_json::json!({"ok":false,"error":{"code":"INTERNAL",
        "message":"The host's reply is larger than this phone accepts for it.","retryable":false}});
    serde_json::to_vec(&event).ok()
}

#[cfg(test)]
#[path = "client_reservations_tests.rs"]
mod tests;
