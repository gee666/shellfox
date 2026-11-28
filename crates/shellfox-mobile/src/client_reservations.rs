//! Result space an operation reserves from the client's 32 MiB event budget,
//! sized to the largest result that method can hand JavaScript. Only file
//! contents reserve the full 8 MiB response, so ordinary requests no longer
//! crowd each other out. A result past its bound fails cleanly instead.
use shellfox_protocol::{RemoteCommand, MAX_RESPONSE_BYTES};

/// Connection, reset and reattach metadata beside the result.
const ENVELOPE: usize = 64 * 1024;
/// Fixed-shape replies that carry at most one host path (≤ 32767 UTF-16 units).
const RECEIPT: usize = 128 * 1024;
/// One session or settings record, or a bounded list: a directory page
/// (500 entries), completions, profiles or one 192 KiB file chunk.
const RECORD: usize = 1024 * 1024;
/// The whole catalog: every session with its tabs, or their stats.
const CATALOG: usize = 4 * 1024 * 1024;
/// Up to 1024 coarse poll events. Terminal output stays native.
const POLL: usize = 2 * 1024 * 1024;

pub(super) const RECEIPT_RESERVE: usize = RECEIPT + ENVELOPE;
pub(super) const POLL_RESERVE: usize = POLL + ENVELOPE;
pub(super) const FULL_RESERVE: usize = MAX_RESPONSE_BYTES + ENVELOPE;

pub(super) fn command(command: &RemoteCommand) -> usize {
    use RemoteCommand as C;
    let result = match command {
        C::ReadFile(_) | C::ReadFileAsset(_) => MAX_RESPONSE_BYTES,
        C::GetSnapshot(_) | C::GetSessionStats(_) => CATALOG,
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
        | C::SetTerminalEnv(_)
        | C::GetTerminalProfiles(_)
        | C::CompleteDirectory(_)
        | C::ListFiles(_)
        | C::ReadFileChunk(_) => RECORD,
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
        | C::CancelTerminalUpload(_) => RECEIPT,
    };
    result + ENVELOPE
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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_file_contents_reserve_a_full_response() {
        let budget = 32 * 1024 * 1024;
        assert_eq!(budget / FULL_RESERVE, 3);
        assert!(
            budget / RECEIPT_RESERVE >= 128,
            "receipts are bounded by the operation count"
        );
        assert!(budget / POLL_RESERVE >= 8);
        assert!(CATALOG + POLL_RESERVE + 8 * (RECORD + ENVELOPE) < budget);
    }

    #[test]
    fn an_oversize_result_fails_cleanly_and_keeps_its_envelope() {
        let event = json!({"operationId":"7","status":0,"resetTerminals":["3"],
            "result":{"ok":true,"value":{"cwd":"x".repeat(4096)}}});
        let small = bounded(event.clone(), 1 << 20).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&small).unwrap(),
            event
        );
        let failed: serde_json::Value =
            serde_json::from_slice(&bounded(event, 1024).unwrap()).unwrap();
        assert_eq!(failed["status"], 0);
        assert_eq!(failed["result"]["ok"], false);
        assert_eq!(failed["result"]["error"]["code"], "INTERNAL");
        assert_eq!(failed["resetTerminals"], json!(["3"]));
        assert_eq!(failed["operationId"], "7");
    }
}
