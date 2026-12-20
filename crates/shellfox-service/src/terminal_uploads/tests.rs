use crate::tests::{default_catalog_profile, scratch};
use crate::Service;
use shellfox_core::{CreateSession, SessionId, SettingsPatch, TabId};
use shellfox_remote::terminal_upload::*;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

const HOUR: Duration = Duration::from_secs(3600);

fn open(data: &Path) -> Service {
    Service::open_owned(data, &std::env::current_exe().unwrap()).unwrap()
}
/// Creates a session and returns it with its tab. Sessions created in the same millisecond
/// with the same title sort by random id, so the new one is found by id, not position.
fn session(service: &Service, data: &Path) -> (SessionId, TabId) {
    let existing: Vec<SessionId> = service
        .host()
        .snapshot()
        .unwrap()
        .sessions
        .iter()
        .map(|session| session.id)
        .collect();
    let created = service
        .host()
        .create_session(CreateSession {
            request_id: SessionId::new(),
            title: None,
            cwd: data.to_string_lossy().into_owned(),
            profile_id: default_catalog_profile(),
        })
        .unwrap();
    let session = created
        .sessions
        .iter()
        .find(|session| !existing.contains(&session.id))
        .unwrap();
    (session.id, session.tabs[0].id)
}
/// Uploads a small file for `tab` through the service's own inbox.
fn upload(service: &mut Service, tab: TabId) -> PathBuf {
    let mut inbox = service.take_uploads().unwrap();
    let actor = UploadActor::new(
        TransferActor::new("peer/client".into(), Uuid::new_v4()).unwrap(),
        TerminalUploadIdentity {
            tab_id: Uuid::parse_str(&tab.to_string()).unwrap(),
            generation: Uuid::new_v4(),
            control_epoch: 1,
        },
        UploadEnvironment::Local,
    )
    .unwrap();
    let allow = |_: &UploadActor| Ok(());
    let started = inbox
        .begin(
            &actor,
            &BeginUpload {
                file_name: "photo.jpg".into(),
                size: 0,
            },
            &allow,
        )
        .unwrap();
    let id = UploadIdentity {
        upload_id: started.upload_id,
    };
    let path = inbox
        .finish(&actor, &id, &allow, &LocalUploadPath)
        .unwrap()
        .path;
    service.put_uploads(inbox);
    PathBuf::from(path)
}
/// An upload as 0.10.0-beta.5/6 left it, with no marker, saved `old` ago.
fn legacy(data: &Path, old: Duration) -> PathBuf {
    let directory = data.join("uploads").join(Uuid::new_v4().to_string());
    fs::create_dir(&directory).unwrap();
    let file = directory.join("old.txt");
    fs::write(&file, "old").unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - old)
        .unwrap();
    file
}
fn retention(service: &Service, hours: u32) {
    service
        .host()
        .save_global_settings(SettingsPatch {
            upload_delete_hours: Some(hours),
            ..SettingsPatch::default()
        })
        .unwrap();
}

#[test]
fn a_starting_host_sweeps_uploads_an_earlier_run_left() {
    let data = scratch();
    let mut service = open(data.path());
    let (_, tab) = session(&service, data.path());
    let recent = upload(&mut service, tab);
    service.shutdown().unwrap();
    drop(service);
    let old = legacy(data.path(), 2 * 24 * HOUR);
    let mut service = open(data.path());
    assert!(!old.exists());
    // Its tab ended with the earlier host, so its upload goes too.
    assert!(!recent.exists());
    service.shutdown().unwrap();
}

#[test]
fn closing_its_terminal_deletes_an_upload() {
    let data = scratch();
    let mut service = open(data.path());
    let (closed, tab) = session(&service, data.path());
    let (_, open_tab) = session(&service, data.path());
    let gone = upload(&mut service, tab);
    let kept = upload(&mut service, open_tab);
    service.pump_uploads();
    assert!(gone.is_file());
    service.delete_session(closed).unwrap();
    service.pump_uploads();
    assert!(!gone.exists());
    assert!(kept.is_file());
    service.shutdown().unwrap();
}

#[test]
fn a_changed_setting_applies_without_a_restart() {
    let data = scratch();
    let mut service = open(data.path());
    let (_, tab) = session(&service, data.path());
    upload(&mut service, tab);
    let old = legacy(data.path(), 2 * HOUR);
    service.shutdown().unwrap();
    drop(service);
    let mut service = open(data.path());
    assert!(old.is_file());
    assert!(service.upload_deadline().unwrap() > std::time::Instant::now());
    retention(&service, 1);
    assert!(service.upload_deadline().unwrap() <= std::time::Instant::now());
    service.pump_uploads();
    assert!(!old.exists());
    service.shutdown().unwrap();
}

#[test]
fn never_keeps_uploads_past_their_age_and_their_terminal() {
    let data = scratch();
    let mut service = open(data.path());
    retention(&service, 0);
    let (session_id, tab) = session(&service, data.path());
    let path = upload(&mut service, tab);
    service.shutdown().unwrap();
    drop(service);
    let old = legacy(data.path(), 365 * 24 * HOUR);
    let mut service = open(data.path());
    service.delete_session(session_id).unwrap();
    service.pump_uploads();
    assert!(old.is_file());
    assert!(path.is_file());
    service.shutdown().unwrap();
}

#[test]
fn an_unusable_inbox_never_stops_the_host() {
    let data = scratch();
    drop(open(data.path()));
    // Not a directory: the inbox can't open, and the host still starts.
    fs::write(data.path().join("uploads"), "not a folder").unwrap();
    let mut service = open(data.path());
    assert!(service.take_uploads().is_none());
    assert!(service.upload_deadline().is_none());
    service.shutdown().unwrap();
}
