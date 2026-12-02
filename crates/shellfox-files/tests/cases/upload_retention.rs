use crate::support::Fixture;
use shellfox_files::*;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn limits(saved_ttl: Option<Duration>) -> UploadLimits {
    UploadLimits {
        saved_ttl,
        ..UploadLimits::default()
    }
}
fn actor(tab_id: Uuid) -> UploadActor {
    UploadActor::new(
        super::streams::actor(),
        TerminalUploadIdentity {
            tab_id,
            generation: Uuid::new_v4(),
            control_epoch: 1,
        },
        UploadEnvironment::Local,
    )
    .unwrap()
}
fn upload(inbox: &mut UploadInbox, actor: &UploadActor, name: &str) -> PathBuf {
    let allow = |_: &UploadActor| Ok(());
    let started = inbox
        .begin(
            actor,
            &BeginUpload {
                file_name: name.into(),
                size: 3,
            },
            &allow,
        )
        .unwrap();
    inbox
        .write_chunk(
            actor,
            &UploadChunk {
                upload_id: started.upload_id,
                offset: 0,
                data: b"abc".to_vec(),
            },
            &allow,
        )
        .unwrap();
    let id = UploadIdentity {
        upload_id: started.upload_id,
    };
    PathBuf::from(
        inbox
            .finish(actor, &id, &allow, &LocalUploadPath)
            .unwrap()
            .path,
    )
}
fn age(path: &Path, by: Duration) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - by)
        .unwrap();
}
/// An upload directory as 0.10.0-beta.5/6 left it: the file and no marker.
fn legacy(root: &Path, name: &str, old: Duration) -> PathBuf {
    let directory = root.join(Uuid::new_v4().to_string());
    fs::create_dir(&directory).unwrap();
    let file = directory.join(name);
    fs::write(&file, "legacy").unwrap();
    age(&file, old);
    file
}

#[test]
fn a_restart_counts_from_the_saved_marker_and_deletes_expired_uploads() {
    let f = Fixture::new();
    let root = f.root.join("uploads");
    let mut inbox = UploadInbox::open(&root, limits(Some(DAY))).unwrap();
    let path = upload(&mut inbox, &actor(Uuid::new_v4()), "photo.jpg");
    assert!(path.parent().unwrap().join(".shellfox-upload").is_file());
    drop(inbox);
    // Another program changing the file's time does not move the clock.
    age(&path, 2 * DAY);
    let inbox = UploadInbox::open(&root, limits(Some(DAY))).unwrap();
    assert_eq!(inbox.usage().saved, 1);
    assert!(path.is_file());
    drop(inbox);
    std::thread::sleep(Duration::from_millis(20));
    let inbox = UploadInbox::open(&root, limits(Some(Duration::from_millis(10)))).unwrap();
    assert_eq!(inbox.usage().saved, 0);
    assert!(!path.parent().unwrap().exists());
}

#[test]
fn legacy_uploads_without_a_marker_expire_by_modification_time() {
    let f = Fixture::new();
    let root = f.root.join("uploads");
    drop(UploadInbox::open(&root, limits(Some(DAY))).unwrap());
    let old = legacy(&root, "old.txt", 2 * DAY);
    let recent = legacy(&root, "recent.txt", Duration::from_secs(60));
    let empty = root.join(Uuid::new_v4().to_string());
    fs::create_dir(&empty).unwrap();
    let inbox = UploadInbox::open(&root, limits(Some(DAY))).unwrap();
    assert!(!old.parent().unwrap().exists());
    assert!(!empty.exists());
    assert!(recent.is_file());
    assert_eq!(inbox.usage().saved, 1);
    let expiry = inbox.next_expiry().unwrap();
    assert!(expiry > SystemTime::now() + DAY - Duration::from_secs(120));
}

#[test]
fn uploads_go_when_their_terminal_tab_ends_unless_kept_forever() {
    let f = Fixture::new();
    let mut inbox = UploadInbox::open(f.root.join("uploads"), limits(Some(DAY))).unwrap();
    let (closed, open) = (Uuid::new_v4(), Uuid::new_v4());
    let gone = upload(&mut inbox, &actor(closed), "gone.txt");
    let kept = upload(&mut inbox, &actor(open), "kept.txt");
    inbox.expire(&|tab| tab == open).unwrap();
    assert!(!gone.parent().unwrap().exists());
    assert!(kept.is_file());
    inbox.set_retention(None).unwrap();
    inbox.expire(&|_| false).unwrap();
    assert!(kept.is_file());
    assert_eq!(inbox.next_expiry(), None);
}

#[test]
fn a_shorter_retention_applies_at_once_and_never_keeps_everything() {
    let f = Fixture::new();
    let root = f.root.join("uploads");
    let mut inbox = UploadInbox::open(&root, limits(None)).unwrap();
    let path = upload(&mut inbox, &actor(Uuid::new_v4()), "a.txt");
    let old = legacy(&root, "old.txt", 365 * DAY);
    drop(inbox);
    let mut inbox = UploadInbox::open(&root, limits(None)).unwrap();
    assert_eq!(inbox.usage().saved, 2);
    assert!(old.is_file());
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(
        inbox
            .set_retention(Some(UPLOAD_RETENTION_MAX + Duration::from_secs(1)))
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
    inbox.set_retention(Some(DAY)).unwrap();
    assert!(!old.exists());
    assert!(path.is_file());
    inbox
        .set_retention(Some(Duration::from_millis(10)))
        .unwrap();
    assert!(!path.exists());
    assert_eq!(inbox.usage().saved, 0);
}

#[test]
fn malformed_entries_are_left_alone_and_never_block_the_inbox() {
    let f = Fixture::new();
    let root = f.root.join("uploads");
    drop(UploadInbox::open(&root, limits(Some(DAY))).unwrap());
    fs::write(root.join("notes.txt"), "keep").unwrap();
    fs::write(
        root.join(Uuid::new_v4().to_string()),
        "a file, not a folder",
    )
    .unwrap();
    let crowded = legacy(&root, "one.txt", 2 * DAY);
    fs::write(crowded.with_file_name("two.txt"), "keep").unwrap();
    let nested = root.join(Uuid::new_v4().to_string());
    fs::create_dir_all(nested.join("inner")).unwrap();
    let forged = legacy(&root, "forged.txt", 2 * DAY);
    fs::write(forged.with_file_name(".shellfox-upload"), "not json").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&f.root, root.join(Uuid::new_v4().to_string())).unwrap();
    let mut inbox = UploadInbox::open(&root, limits(Some(DAY))).unwrap();
    assert_eq!(inbox.usage().saved, 0);
    for kept in [&root.join("notes.txt"), &crowded, &forged] {
        assert!(kept.is_file(), "{kept:?}");
    }
    assert!(nested.join("inner").is_dir());
    assert!(f.root.is_dir());
    upload(&mut inbox, &actor(Uuid::new_v4()), "works.txt");
}

#[test]
fn file_explorer_writes_are_never_swept() {
    let f = Fixture::new();
    let root = f.root.join("uploads");
    let mut inbox = UploadInbox::open(&root, limits(Some(DAY))).unwrap();
    let tab = Uuid::new_v4();
    let path = upload(&mut inbox, &actor(tab), "photo.jpg");
    let folder = path
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    for created in [
        "notes.txt".to_owned(),
        format!("uploads/{folder}/unzipped.txt"),
    ] {
        f.service
            .create_file(&CreateFile {
                path: created,
                text: "mine".into(),
            })
            .unwrap();
    }
    inbox.expire(&|_| false).unwrap();
    assert!(!path.exists());
    assert_eq!(f.read("notes.txt"), b"mine");
    assert_eq!(
        fs::read(path.with_file_name("unzipped.txt")).unwrap(),
        b"mine"
    );
    drop(inbox);
    std::thread::sleep(Duration::from_millis(20));
    drop(UploadInbox::open(&root, limits(Some(Duration::from_millis(10)))).unwrap());
    assert_eq!(f.read("notes.txt"), b"mine");
    assert!(path.with_file_name("unzipped.txt").is_file());
}
