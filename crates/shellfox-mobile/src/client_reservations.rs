//! Result space an operation reserves from the client's 32 MiB event budget.
//!
//! Replies whose protocol limits bound them reserve exactly that bound, and a
//! larger one fails as a protocol error. Replies bounded only by the 8 MiB
//! response reserve a 1 MiB "stretch" tier: a bigger result is still delivered
//! and charged at its real size, so admission stops until the budget recovers.
//! Nothing is ever sent twice to make a result fit.
use shellfox_protocol::{
    RemoteCommand, MAX_RESPONSE_BYTES, MESSAGE_UNITS, PATH_UNITS, POLL_EVENTS, UPLOAD_NAME_UNITS,
};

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

pub(super) const EVENT_BUDGET: usize = 32 * 1024 * 1024;
pub(super) const RECEIPT_RESERVE: usize = RECEIPT + ENVELOPE;
pub(super) const POLL_RESERVE: usize = POLL + ENVELOPE;
pub(super) const FULL_RESERVE: usize = MAX_RESPONSE_BYTES + ENVELOPE;
const STRETCH_RESERVE: usize = 1024 * 1024 + ENVELOPE;
/// Stretch operations admitted at once. Each can deliver up to FULL_RESERVE,
/// so queued events plus reservations stay within MEMORY_BOUND.
const STRETCHING: usize = 3;
pub(super) const MEMORY_BOUND: usize = EVENT_BUDGET + STRETCHING * (FULL_RESERVE - STRETCH_RESERVE);
// Three full reads fit beside a poll and a few receipts, and receipts are
// limited by the 128 live operations rather than by the budget. The stretch
// tier is told apart by its size, so it must not equal any other reservation.
const _: () = assert!(3 * FULL_RESERVE + POLL_RESERVE + 4 * RECEIPT_RESERVE <= EVENT_BUDGET);
const _: () = assert!(EVENT_BUDGET / RECEIPT_RESERVE >= 128);
const _: () = assert!(
    STRETCH_RESERVE != RECEIPT_RESERVE
        && STRETCH_RESERVE != POLL_RESERVE
        && STRETCH_RESERVE != FULL_RESERVE
        && STRETCH_RESERVE != super::runtime::SMALL_RESERVE
);
const _: () = assert!(MEMORY_BOUND == 53 * 1024 * 1024);

pub(super) fn command(command: &RemoteCommand) -> usize {
    use RemoteCommand as C;
    match command {
        C::ReadFile(_) | C::ReadFileAsset(_) => FULL_RESERVE,
        // A catalog, a session or settings record, a listing, a chunk or a list
        // of link matches is bounded only by the response limit.
        C::GetSnapshot(_)
        | C::GetSessionStats(_)
        | C::GetTabParents(_)
        | C::GetTerminalProfiles(_)
        | C::ListFiles(_)
        | C::ReadFileChunk(_)
        | C::CompleteDirectory(_)
        | C::ResolveFileLink(_)
        | C::CreateSession(_)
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
        | C::SetTerminalEnv(_) => STRETCH_RESERVE,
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
        | C::CancelTerminalUpload(_) => RECEIPT_RESERVE,
    }
}

/// Whether another operation with `reservation` may be admitted beside the
/// live ones. Only the stretch tier has a count limit.
pub(super) fn admits(live: impl Iterator<Item = usize>, reservation: usize) -> bool {
    reservation != STRETCH_RESERVE
        || live.filter(|held| *held == STRETCH_RESERVE).count() < STRETCHING
}

/// The largest completion an operation with `reservation` may deliver.
pub(super) fn limit(reservation: usize) -> usize {
    if reservation == STRETCH_RESERVE {
        FULL_RESERVE
    } else {
        reservation
    }
}

/// Keeps a completion within its limit: a result too large for it is
/// replaced by a typed failure, and the envelope is kept so recovery still runs.
pub(super) fn bounded(mut event: serde_json::Value, limit: usize) -> Option<Vec<u8>> {
    let bytes = serde_json::to_vec(&event).ok()?;
    if bytes.len() <= limit {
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
