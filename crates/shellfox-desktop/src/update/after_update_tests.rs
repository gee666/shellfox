use super::*;
use semver::Version;
use std::fs;

fn previous() -> Version {
    Version::new(0, 0, 1)
}

fn installing(desktop: &Path, backup: Option<std::path::PathBuf>) {
    journal::save(
        desktop,
        &Journal {
            from: previous(),
            to: current(),
            phase: Phase::Installing,
            reason: None,
            backup,
            package: None,
            attempts: 0,
        },
    )
    .unwrap();
}

#[test]
fn a_ready_host_proves_the_update_and_drops_the_backup_and_download() {
    let desktop = tempfile::tempdir().unwrap();
    let stage = desktop.path().join(".Shellfox-update-abc");
    fs::create_dir_all(stage.join("previous.app")).unwrap();
    let download = check::downloads(desktop.path()).join("id");
    fs::create_dir_all(&download).unwrap();
    installing(desktop.path(), Some(stage.join("previous.app")));
    started(desktop.path());
    assert_eq!(journal::load(desktop.path()), None);
    assert!(!stage.exists() && !download.exists());
}

#[test]
fn a_failed_first_start_rolls_back_and_says_why() {
    let desktop = tempfile::tempdir().unwrap();
    installing(desktop.path(), None);
    let mut restored = None;
    let notice = roll_back_failed_start(
        desktop.path(),
        &anyhow::anyhow!("the terminal host exited"),
        |journal, reason| {
            restored = Some((journal.from.clone(), reason.to_owned()));
            Ok(())
        },
    )
    .expect("handled");
    assert_eq!(
        restored,
        Some((previous(), "the terminal host exited".into()))
    );
    assert!(notice.contains("could not start: the terminal host exited"));
    assert!(notice.contains("Going back to Shellfox 0.0.1"));
}

#[test]
fn a_broken_install_rolls_back_with_the_typed_message() {
    let desktop = tempfile::tempdir().unwrap();
    installing(desktop.path(), None);
    let broken = StartupError::InstallBroken {
        path: "shellfox-cli".into(),
        detail: "missing".into(),
    };
    let message = broken.message();
    let error = anyhow::anyhow!("spawn failed").context(broken);
    let notice = roll_back_failed_start(desktop.path(), &error, |_, _| Ok(())).unwrap();
    assert!(notice.contains(&message), "{notice}");
}

#[test]
fn data_upgraded_by_the_failed_version_points_to_resume() {
    let desktop = tempfile::tempdir().unwrap();
    journal::save(
        desktop.path(),
        &Journal {
            from: current(),
            to: Version::new(current().major + 1, 0, 0),
            phase: Phase::RolledBack,
            reason: None,
            backup: None,
            package: None,
            attempts: 0,
        },
    )
    .unwrap();
    let error = anyhow::anyhow!("x").context(StartupError::StorageNewer { path: "db".into() });
    let notice = roll_back_failed_start(desktop.path(), &error, |_, _| panic!()).unwrap();
    assert!(notice.ends_with("shellfox update --resume"), "{notice}");
}

#[test]
fn a_failed_rollback_names_the_command_to_retry_it() {
    let desktop = tempfile::tempdir().unwrap();
    installing(desktop.path(), None);
    let notice = roll_back_failed_start(desktop.path(), &anyhow::anyhow!("boom"), |_, _| {
        anyhow::bail!("offline")
    })
    .unwrap();
    assert!(notice.contains("failed: offline"));
    assert!(notice.ends_with("Run: shellfox update --rollback"));
}

#[test]
fn errors_with_an_in_place_fix_or_without_an_update_are_not_rolled_back() {
    let desktop = tempfile::tempdir().unwrap();
    let never = |_: &Journal, _: &str| -> Result<()> { panic!("must not roll back") };
    // No pending update.
    assert!(roll_back_failed_start(desktop.path(), &anyhow::anyhow!("x"), never).is_none());
    installing(desktop.path(), None);
    let other = anyhow::Error::new(shellfox_service::local::OtherBuildRunning);
    assert!(roll_back_failed_start(desktop.path(), &other, never).is_none());
    let quit = anyhow::Error::new(crate::data_repair::Declined).context("Host startup ended.");
    assert!(roll_back_failed_start(desktop.path(), &quit, never).is_none());
    // The 0.10.0-beta.5 incident: the repair flow fixes it, a rollback would not.
    let foreign = anyhow::anyhow!("refused").context(StartupError::DataDirUnexpectedItems {
        root: desktop.path().into(),
        items: vec!["uploads".into()],
    });
    assert!(roll_back_failed_start(desktop.path(), &foreign, never).is_none());
    // The update stays pending for the next start.
    assert!(journal::load(desktop.path()).unwrap().unproven(&current()));
}

#[test]
fn the_restored_version_keeps_the_reason_but_not_the_failed_bundle() {
    let desktop = tempfile::tempdir().unwrap();
    let stage = desktop.path().join(".Shellfox-update-abc");
    fs::create_dir_all(stage.join("previous.app")).unwrap();
    let failed = Version::new(current().major + 1, 0, 0);
    journal::save(
        desktop.path(),
        &Journal {
            from: current(),
            to: failed.clone(),
            phase: Phase::RolledBack,
            reason: Some("host exited".into()),
            backup: Some(stage.join("previous.app")),
            package: None,
            attempts: 0,
        },
    )
    .unwrap();
    started(desktop.path());
    let journal = journal::load(desktop.path()).unwrap();
    assert_eq!(journal.reason.as_deref(), Some("host exited"));
    assert_eq!(journal.backup, None);
    assert!(!stage.exists());
    assert!(journal.restored(&current()));
}

#[test]
fn only_update_stages_are_removed() {
    let scratch = tempfile::tempdir().unwrap();
    let other = scratch.path().join("Applications");
    fs::create_dir_all(other.join("Shellfox.app")).unwrap();
    assert!(!remove_backup(&other.join("Shellfox.app")));
    assert!(other.exists());
}

#[test]
fn a_kept_package_rolls_back_offline_and_a_ready_start_deletes_it() {
    use sha2::Digest;
    let desktop = tempfile::tempdir().unwrap();
    let directory = super::super::previous::directory(desktop.path());
    fs::create_dir_all(&directory).unwrap();
    let file = directory.join("shellfox_0.0.1_amd64.deb");
    fs::write(&file, b"deb").unwrap();
    let kept = Kept {
        file: file.clone(),
        size: 3,
        sha256: format!("{:x}", sha2::Sha256::digest(b"deb")),
    };
    let journal = Journal {
        from: previous(),
        to: current(),
        phase: Phase::Installing,
        reason: None,
        backup: None,
        package: Some(kept.clone()),
        attempts: 0,
    };
    // No feed is reached: the kept file is verified and used as it is.
    let package = previous_package(&Platform::Manual("test"), &journal, desktop.path()).unwrap();
    assert_eq!(package.kept, kept);
    journal::save(desktop.path(), &journal).unwrap();
    started(desktop.path());
    assert!(!directory.exists());
}
