use super::*;
use serde_json::{json, Value};
use shellfox_protocol::{
    Directory, FileReadTransfer, TerminalEvent, TerminalUploadResult, Validate, FILE_CHUNK_BYTES,
};

/// The longest valid string of `units`, each a 3-byte UTF-8 character.
fn widest(prefix: &str, units: usize) -> String {
    format!(
        "{prefix}{}",
        "\u{FFFF}".repeat(units - prefix.encode_utf16().count())
    )
}
fn largest<T: serde::de::DeserializeOwned + serde::Serialize + Validate>(value: Value) -> usize {
    let typed: T = serde_json::from_value(value).unwrap();
    typed.validate().unwrap();
    serde_json::to_vec(&typed).unwrap().len()
}
const ID: &str = "10000000-0000-4000-8000-000000000001";

#[test]
fn receipts_hold_the_largest_reply_their_protocol_limits_allow() {
    let path = widest("/", PATH_UNITS);
    let directory = largest::<Directory>(json!({"cwd": path}));
    let transfer = largest::<FileReadTransfer>(json!({
        "transferId": ID, "path": path, "size": 1_000_000, "revision": "f".repeat(64),
        "kind": "binary", "mimeType": widest("", 100), "chunkBytes": FILE_CHUNK_BYTES,
    }));
    let upload = largest::<TerminalUploadResult>(json!({
        "path": path, "fileName": widest("", UPLOAD_NAME_UNITS), "size": 1_000_000,
    }));
    for bytes in [directory, transfer, upload] {
        assert!(
            bytes > 3 * PATH_UNITS && bytes <= RECEIPT,
            "{bytes} > {RECEIPT}"
        );
    }
}

#[test]
fn a_poll_holds_its_most_events_at_their_largest() {
    let error: TerminalEvent = serde_json::from_value(json!({"type":"error","tabId":ID,
        "generation":ID,"controlEpoch":u32::MAX,"error":{"code":"INTERNAL",
        "message":widest("", MESSAGE_UNITS),"retryable":false}}))
    .unwrap();
    error.validate().unwrap();
    let coarse = json!({"type":"terminal","event":error});
    // One byte more per event for the separating comma.
    assert!(serde_json::to_vec(&coarse).unwrap().len() < COARSE_EVENT);
}

#[test]
fn an_oversize_result_fails_cleanly_and_keeps_its_envelope() {
    let event = json!({"operationId":"7","status":0,"resetTerminals":["3"],
        "result":{"ok":true,"value":{"cwd":"x".repeat(4096)}}});
    let small = bounded(event.clone(), 1 << 20).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&small).unwrap(), event);
    let failed: Value = serde_json::from_slice(&bounded(event, 1024).unwrap()).unwrap();
    assert_eq!(failed["status"], 0);
    assert_eq!(failed["result"]["ok"], false);
    assert_eq!(failed["result"]["error"]["code"], "INTERNAL");
    assert_eq!(failed["resetTerminals"], json!(["3"]));
    assert_eq!(failed["operationId"], "7");
}
