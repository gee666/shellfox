//! The data root allowlist, its typed refusals, and the agreed repair.
use super::root_entries::{Kind, ROOT_ENTRIES};
use super::*;
use crate::startup_error::RepairAction;
use crate::tests::helper;

fn scratch() -> tempfile::TempDir {
    let root =
        std::fs::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tmp")).unwrap();
    tempfile::Builder::new()
        .prefix("root-entries-")
        .tempdir_in(root)
        .unwrap()
}
fn data(scratch: &tempfile::TempDir) -> PathBuf {
    let data = scratch.path().join("host");
    std::fs::create_dir(&data).unwrap();
    data
}
fn refusal(data: &Path, owner: bool) -> Option<StartupError> {
    let (helper, digest) = helper();
    match PrivateDirectory::plan(data, &helper, digest, owner) {
        Ok(_) => None,
        Err(error) => Some(StartupError::find(&error).expect("typed").clone()),
    }
}
fn unexpected(data: &Path) -> Vec<String> {
    match refusal(data, true) {
        Some(StartupError::DataDirUnexpectedItems { items, .. }) => items,
        other => panic!("not refused for unexpected items: {other:?}"),
    }
}
fn litter(data: &Path) {
    for name in [".DS_Store", "Thumbs.db", "desktop.ini"] {
        std::fs::write(data.join(name), b"os").unwrap();
    }
}

#[test]
fn every_listed_entry_and_os_litter_is_accepted() {
    let scratch = scratch();
    let data = data(&scratch);
    for (name, kind) in ROOT_ENTRIES {
        match kind {
            Kind::Directory => std::fs::create_dir(data.join(name)).unwrap(),
            Kind::File => std::fs::write(data.join(name), b"").unwrap(),
        }
    }
    litter(&data);
    assert_eq!(refusal(&data, true), None);
}

#[test]
fn unexpected_entries_are_named_and_only_refused_for_the_owner() {
    let scratch = scratch();
    let data = data(&scratch);
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    std::fs::create_dir(data.join("backup")).unwrap();
    std::fs::create_dir(data.join(UPLOADS_DIRECTORY)).unwrap();
    litter(&data);
    assert_eq!(unexpected(&data), ["backup", "notes.txt"]);
    // Clients change no permissions; a running host stays reachable.
    assert_eq!(refusal(&data, false), None);
}

#[test]
fn a_listed_entry_of_the_wrong_type_is_named() {
    let scratch = scratch();
    let data = data(&scratch);
    std::fs::write(data.join(UPLOADS_DIRECTORY), b"not a folder").unwrap();
    assert_eq!(
        refusal(&data, true),
        Some(StartupError::DataDirItemInvalid {
            root: HostRoot::inspect(&data).unwrap().path().into(),
            item: UPLOADS_DIRECTORY.into(),
        })
    );
}

#[test]
fn moving_aside_keeps_the_items_beside_the_root_and_the_root_starts() {
    let scratch = scratch();
    let data = data(&scratch);
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    std::fs::create_dir_all(data.join("backup/inner")).unwrap();
    std::fs::write(data.join(WINDOW_STATE_FILE), b"{}").unwrap();
    litter(&data);
    let report = repair_root(&data, RepairAction::Move, &unexpected(&data)).unwrap();
    assert_eq!(report.items, ["backup", "notes.txt"]);
    let aside = report.moved_to.expect("moved aside");
    assert_eq!(
        aside.parent(),
        Some(HostRoot::inspect(scratch.path()).unwrap().path())
    );
    assert!(aside
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("host-unexpected-"));
    assert_eq!(std::fs::read(aside.join("notes.txt")).unwrap(), b"mine");
    assert!(aside.join("backup/inner").is_dir());
    assert!(data.join(WINDOW_STATE_FILE).is_file() && data.join("Thumbs.db").is_file());
    assert_eq!(refusal(&data, true), None);
    // A second repair finds nothing and creates no folder.
    assert_eq!(
        repair_root(&data, RepairAction::Move, &report.items).unwrap(),
        crate::startup_error::RepairReport::default()
    );
}

#[test]
fn deleting_removes_only_the_unexpected_items() {
    let scratch = scratch();
    let data = data(&scratch);
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    std::fs::create_dir_all(data.join("backup/inner")).unwrap();
    std::fs::write(data.join(WINDOW_STATE_FILE), b"{}").unwrap();
    let report = repair_root(&data, RepairAction::Delete, &unexpected(&data)).unwrap();
    assert_eq!(report.items, ["backup", "notes.txt"]);
    assert_eq!(report.moved_to, None);
    assert!(!data.join("notes.txt").exists() && !data.join("backup").exists());
    assert!(data.join(WINDOW_STATE_FILE).is_file());
    assert_eq!(refusal(&data, true), None);
}

#[test]
fn an_item_the_user_was_not_shown_is_kept_and_reported_next() {
    let scratch = scratch();
    let data = data(&scratch);
    std::fs::write(data.join("notes.txt"), b"mine").unwrap();
    let shown = unexpected(&data);
    std::fs::write(data.join("later.txt"), b"new").unwrap();
    let report = repair_root(&data, RepairAction::Delete, &shown).unwrap();
    assert_eq!(report.items, ["notes.txt"]);
    assert_eq!(std::fs::read(data.join("later.txt")).unwrap(), b"new");
    assert_eq!(unexpected(&data), ["later.txt"]);
    // A listed name of an entry Shellfox owns is never acted on.
    std::fs::write(data.join(WINDOW_STATE_FILE), b"{}").unwrap();
    let listed = [WINDOW_STATE_FILE.to_owned(), "later.txt".into()];
    repair_root(&data, RepairAction::Delete, &listed).unwrap();
    assert!(data.join(WINDOW_STATE_FILE).is_file() && !data.join("later.txt").exists());
}

#[cfg(unix)]
#[test]
fn links_are_refused_with_their_path_and_deleted_only_as_links() {
    let scratch = scratch();
    let real = data(&scratch);
    let link = scratch.path().join("linked");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(
        refusal(&link, true),
        Some(StartupError::DataDirLinked { path: link.clone() })
    );
    let target = scratch.path().join("kept");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("file"), b"kept").unwrap();
    std::os::unix::fs::symlink(&target, real.join("elsewhere")).unwrap();
    repair_root(&real, RepairAction::Delete, &["elsewhere".into()]).unwrap();
    assert!(!real.join("elsewhere").exists());
    assert_eq!(std::fs::read(target.join("file")).unwrap(), b"kept");
    std::os::unix::fs::symlink(&target, real.join(TERMINAL_HOME_DIRECTORY)).unwrap();
    assert!(matches!(
        refusal(&real, true),
        Some(StartupError::DataDirItemInvalid { item, .. }) if item == TERMINAL_HOME_DIRECTORY
    ));
}

#[cfg(windows)]
#[test]
fn junctions_are_refused_with_their_path_and_deleted_only_as_links() {
    let junction = |link: &Path, target: &Path| {
        let status = shellfox_test_support::hidden_command("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    };
    let scratch = scratch();
    let real = data(&scratch);
    let root = HostRoot::inspect(scratch.path()).unwrap().path().to_owned();
    let link = root.join("linked");
    junction(&link, &real);
    assert_eq!(
        refusal(&link, true),
        Some(StartupError::DataDirLinked { path: link.clone() })
    );
    let target = root.join("kept");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("file"), b"kept").unwrap();
    junction(&real.join("elsewhere"), &target);
    repair_root(&real, RepairAction::Delete, &["elsewhere".into()]).unwrap();
    assert!(std::fs::symlink_metadata(real.join("elsewhere")).is_err());
    assert_eq!(std::fs::read(target.join("file")).unwrap(), b"kept");
    junction(&real.join(TERMINAL_HOME_DIRECTORY), &target);
    assert!(matches!(
        refusal(&real, true),
        Some(StartupError::DataDirItemInvalid { item, .. }) if item == TERMINAL_HOME_DIRECTORY
    ));
}
