use super::*;
use std::{sync::Arc, time::Duration};

fn audit(host: &Host) -> Vec<(String, String)> {
    let inner = host.lock().unwrap();
    let rows = inner
        .db
        .prepare("SELECT table_name, kind FROM activity_audit ORDER BY table_name, kind")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    rows
}

#[test]
fn activity_writes_only_changed_session_metadata_and_replays_in_both_modes() {
    for journaled in [false, true] {
        // Host::open fails in the macOS system temp folder; keep data under tmp/ like the other host tests.
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tmp");
        std::fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let host = Host::open(directory.path()).unwrap();
        let mut ids = Vec::new();
        for index in 0..14 {
            let snapshot = host
                .create_session(CreateSession {
                    request_id: SessionId::new(),
                    title: Some(format!("session {index}")),
                    cwd: "/work".into(),
                    profile_id: ProfileId::default(),
                })
                .unwrap();
            ids.push(snapshot.selection.session_id.unwrap());
        }
        host.add_tab(
            ids[0],
            AddTab {
                title: None,
                cwd: None,
                profile_id: ProfileId::default(),
                parent_id: None,
            },
        )
        .unwrap();
        if journaled {
            host.start_journal(JournalHooks {
                committed: Arc::new(|_| {}),
                durable: Arc::new(|_| {}),
            })
            .unwrap();
        }
        {
            let inner = host.lock().unwrap();
            inner
                .db
                .execute_batch("CREATE TEMP TABLE activity_audit(table_name TEXT, kind TEXT);")
                .unwrap();
            for table in [
                "sessions",
                "tabs",
                "requests",
                "session_creation_facts",
                "host_state",
            ] {
                for kind in ["INSERT", "UPDATE", "DELETE"] {
                    inner
                        .db
                        .execute_batch(&format!(
                            "CREATE TEMP TRIGGER audit_{table}_{kind} AFTER {kind} ON main.{table}
                         BEGIN INSERT INTO activity_audit VALUES('{table}', '{kind}'); END;"
                        ))
                        .unwrap();
                }
            }
        }
        let before = host.snapshot().unwrap();
        let seq = host.written().unwrap();
        let original = &before
            .sessions
            .iter()
            .find(|s| s.id == ids[0])
            .unwrap()
            .updated_at;
        let at = activity_utc_timestamp(activity_unix_ms(original).unwrap() + 1000).unwrap();
        let touched = host.record_session_activity(ids[0], &at).unwrap();
        assert_eq!(
            audit(&host),
            [
                ("host_state".into(), "UPDATE".into()),
                ("sessions".into(), "UPDATE".into())
            ]
        );
        assert_eq!(host.written().unwrap(), seq + 1);
        assert_eq!(touched.revision, before.revision + 1);
        for session in &before.sessions {
            let after = touched
                .sessions
                .iter()
                .find(|s| s.id == session.id)
                .unwrap();
            assert_eq!(after.tabs, session.tabs);
            if session.id != ids[0] {
                assert_eq!(after, session);
            }
        }
        // Equal/older touches do not even enter the journal.
        for unchanged in [&at, original] {
            assert_eq!(
                host.record_session_activity(ids[0], unchanged).unwrap(),
                touched
            );
        }
        assert_eq!(audit(&host).len(), 2);
        assert_eq!(host.written().unwrap(), seq + 1);
        host.flush(Duration::from_secs(10)).unwrap();
        drop(host);
        let reopened = Host::open(directory.path()).unwrap().snapshot().unwrap();
        let tabless = |snapshot: &Snapshot| -> Vec<Session> {
            let mut sessions = snapshot.sessions.clone();
            sessions.iter_mut().for_each(|session| session.tabs.clear());
            sessions
        };
        // Tabs end with the host; the touched session time stays.
        assert_eq!(tabless(&reopened), tabless(&touched));
    }
}
