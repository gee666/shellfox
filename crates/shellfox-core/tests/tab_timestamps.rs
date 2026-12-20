use serde_json::{json, Value};
use shellfox_core::*;
fn tab() -> Value {
    json!({"id":TabId::new(),"sessionId":SessionId::new(),"title":"Shell 1","cwd":"/work","ordinal":0,"createdAt":"2026-07-07T12:00:01.000Z","profileId":"login-shell"})
}
#[test]
fn a_tab_needs_a_valid_utc_creation_time() {
    let mut raw = tab();
    let parsed: Tab = serde_json::from_value(raw.clone()).unwrap();
    parsed.validate().unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), raw);
    for value in [
        "",
        "not a time",
        "2026-07-07T12:00:01+02:00",
        "2026-07-07T12:00:01+00:00",
    ] {
        raw["createdAt"] = json!(value);
        assert!(
            serde_json::from_value::<Tab>(raw.clone())
                .unwrap()
                .validate()
                .is_err(),
            "accepted {value}"
        );
    }
    raw.as_object_mut().unwrap().remove("createdAt");
    assert!(serde_json::from_value::<Tab>(raw).is_err());
}
