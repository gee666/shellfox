//! An update that fails its first start rolls back to the previous 0.10.0-beta build, which
//! must still open the store this build wrote.
use rusqlite::Connection;
use serde::Deserialize;
use shellfox_host::*;
use std::path::PathBuf;

/// The settings parser of 0.10.0-beta.1 through beta.6 (`shellfox-core` Settings), with the
/// same strict field set and the same required fields.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Beta6Settings {
    version: u8,
    accent_color: String,
    #[serde(default)]
    background_color: Option<String>,
    adapter_id: SettingsAdapter,
    shell_id: SettingsShell,
    shell_executable: Option<String>,
    process_rules: Vec<SettingsProcessRule>,
    #[serde(default)]
    history_page_size: Option<u32>,
    #[serde(default)]
    session_settle_hours: Option<f64>,
    #[serde(default)]
    session_delete_hours: Option<f64>,
    #[serde(default)]
    auto_update: Option<bool>,
    #[serde(default)]
    terminal_profile_id: Option<Option<String>>,
    #[serde(default)]
    terminal_env: Vec<EnvVar>,
}

#[test]
fn settings_this_build_saves_still_parse_in_the_beta_builds() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tmp")
        .join(format!("beta-rollback-{}", SessionId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = Host::open(&dir).unwrap();
    let guard = ResourceGuardSettings {
        enabled: true,
        config: Some("check_interval_seconds: 7\n".into()),
    };
    for hours in [168, 0] {
        let saved = host
            .save_global_settings(SettingsPatch {
                upload_delete_hours: Some(hours),
                max_terminals: Some(100),
                history_page_size: Some(31),
                resource_guard: Some(guard.clone()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(saved.upload_delete_hours, hours);
        assert_eq!(host.global_settings().unwrap().upload_delete_hours, hours);
    }
    drop(host);
    let db = Connection::open(dir.join(STORE_FILENAME)).unwrap();
    // The beta builds refuse a newer store version.
    let version: i32 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 6);
    // The exact query the beta builds read settings with.
    let raw: String = db
        .query_row(
            "SELECT json_remove(value,'$.pythonPath') FROM global_settings WHERE id=1 AND length(CAST(value AS BLOB))<=4194304",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let old: Beta6Settings = serde_json::from_str(&raw).unwrap();
    assert_eq!(old.history_page_size, Some(31));
    drop(db);
    let host = Host::open(&dir).unwrap();
    assert_eq!(host.global_settings().unwrap().upload_delete_hours, 0);
    assert_eq!(host.global_settings().unwrap().max_terminals, 100);
    assert_eq!(host.global_settings().unwrap().resource_guard, guard);
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The tab parser of 0.10.5 and earlier, with its required `state`.
#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviousTab {
    id: TabId,
    session_id: SessionId,
    title: String,
    #[serde(default)]
    use_process_title: bool,
    cwd: String,
    ordinal: u32,
    #[serde(default)]
    created_at: Option<String>,
    profile_id: ProfileId,
    #[serde(default)]
    wsl_launch: Option<WslLaunchBinding>,
    state: String,
}

#[test]
fn tab_rows_this_build_saves_still_parse_in_the_previous_build() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tmp")
        .join(format!("tab-rollback-{}", SessionId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = Host::open(&dir).unwrap();
    host.create_session(CreateSession {
        request_id: SessionId::new(),
        title: None,
        cwd: "/work".into(),
        profile_id: ProfileId::default(),
    })
    .unwrap();
    drop(host);
    // A crash leaves the rows; the previous build must still read them.
    let db = Connection::open(dir.join(STORE_FILENAME)).unwrap();
    let raw: String = db
        .query_row("SELECT value FROM tabs", [], |row| row.get(0))
        .unwrap();
    let old: PreviousTab = serde_json::from_str(&raw).unwrap();
    assert_eq!(old.state, "pending");
    drop(db);
    assert!(Host::open(&dir).unwrap().snapshot().unwrap().sessions[0]
        .tabs
        .is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
