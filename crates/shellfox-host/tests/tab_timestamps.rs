use chrono::{SecondsFormat, Utc};
use rusqlite::Connection;
use shellfox_host::*;
use std::path::PathBuf;
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tmp")
            .join(format!("tab-timestamps-{}", SessionId::new()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn db(&self) -> Connection {
        Connection::open(self.0.join(STORE_FILENAME)).unwrap()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn request() -> CreateSession {
    CreateSession {
        request_id: SessionId::new(),
        title: None,
        cwd: "/work/project".into(),
        profile_id: ProfileId::default(),
    }
}
fn add() -> AddTab {
    AddTab {
        title: None,
        cwd: None,
        profile_id: ProfileId::default(),
        parent_id: None,
    }
}
#[test]
fn new_shell_titles_use_session_ordinals_and_allow_explicit_names() {
    let scratch = Scratch::new();
    let host = Host::open(&scratch.0).unwrap();
    let initial = host.create_session(request()).unwrap();
    let session = initial.sessions[0].id;
    let first = &initial.sessions[0].tabs[0];
    assert_eq!(first.title, "Shell 1");
    let next = host.add_tab(session, add()).unwrap();
    assert_eq!(next.sessions[0].tabs[1].title, "Shell 2");
    host.close_tab(first.id).unwrap();
    let next = host.add_tab(session, add()).unwrap();
    assert_eq!(next.sessions[0].tabs[1].title, "Shell 3");
    let named = host
        .add_tab(
            session,
            AddTab {
                title: Some("Logs".into()),
                ..add()
            },
        )
        .unwrap();
    assert_eq!(named.sessions[0].tabs[2].title, "Logs");
}

fn assert_captured(created: &str, before: i64, after: i64) {
    let actual = chrono::DateTime::parse_from_rfc3339(created)
        .unwrap()
        .timestamp_millis();
    assert!(
        (before..=after).contains(&actual),
        "{actual} not captured within {before}..={after}"
    );
}
#[test]
fn new_tabs_capture_real_time_not_the_historical_session_birth() {
    let scratch = Scratch::new();
    let host = Host::open(&scratch.0).unwrap();
    let input = request();
    let before = Utc::now().timestamp_millis();
    let first = host.create_session(input.clone()).unwrap();
    let after = Utc::now().timestamp_millis();
    let session = first.sessions[0].id;
    assert_captured(&first.sessions[0].tabs[0].created_at, before, after);
    assert_eq!(
        host.create_session(input).unwrap(),
        first,
        "retry must not recreate the intent timestamp"
    );
    drop(host);
    // An older session proves add_tab captures its own time. Equal timestamps
    // under a frozen or low-resolution clock remain legal.
    let historical =
        (Utc::now() - chrono::Duration::days(1)).to_rfc3339_opts(SecondsFormat::Millis, true);
    scratch
        .db()
        .execute(
            "UPDATE sessions SET value=json_set(value,'$.createdAt',?1)",
            [&historical],
        )
        .unwrap();
    let host = Host::open(&scratch.0).unwrap();
    let before = Utc::now().timestamp_millis();
    let next = host.add_tab(session, add()).unwrap();
    let after = Utc::now().timestamp_millis();
    let tab = &next.sessions[0].tabs[0];
    assert_captured(&tab.created_at, before, after);
    assert_ne!(tab.created_at, historical);
    let (id, time) = (tab.id, tab.created_at.clone());
    host.rename_tab(id, "renamed").unwrap();
    assert_eq!(
        host.snapshot().unwrap().sessions[0].tabs[0].created_at,
        time
    );
}
#[test]
fn saved_tabs_are_dropped_unread_when_the_store_opens() {
    let scratch = Scratch::new();
    let host = Host::open(&scratch.0).unwrap();
    host.create_session(request()).unwrap();
    drop(host);
    // Even a row this build can't read ends with the previous host.
    scratch
        .db()
        .execute("UPDATE tabs SET value='{}'", [])
        .unwrap();
    let snapshot = Host::open(&scratch.0).unwrap().snapshot().unwrap();
    assert!(snapshot.sessions[0].tabs.is_empty());
    assert_eq!(snapshot.selection.session_id, Some(snapshot.sessions[0].id));
    assert_eq!(snapshot.selection.tab_id, None);
    let rows: i64 = scratch
        .db()
        .query_row("SELECT count(*) FROM tabs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}
