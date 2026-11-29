use super::*;
use crate::headless_layout::{active, normalize, POINTER};
use crate::headless_release::parse_asset;

fn archive(source_parent: &Path, output: &Path) {
    let tar = if cfg!(windows) {
        Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe")
    } else {
        "/usr/bin/tar".into()
    };
    let mut command = shellfox_test_support::hidden_command(tar);
    if cfg!(windows) {
        command.args(["-a", "-cf"]);
    } else {
        command.arg("-czf");
    }
    let status = command
        .arg(output)
        .arg("-C")
        .arg(source_parent)
        .arg(root_name())
        .status()
        .unwrap();
    assert!(status.success());
}

/// An original 0.10.0 package and a built 0.10.1 archive beside it.
fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let parent = normalize(temp.path());
    let anchor = parent.join(root_name());
    crate::headless_package::tests::fake_package(&anchor, "0.10.0");
    let source = parent.join("source");
    crate::headless_package::tests::fake_package(&source.join(root_name()), "0.10.1");
    let built = parent.join("built-archive");
    archive(&source, &built);
    std::fs::remove_dir_all(&source).unwrap();
    (temp, anchor, built)
}

fn ready(_: &Path, _: &str) -> Result<()> {
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn a_verified_archive_is_installed_beside_the_anchor_and_selected() {
    let (_temp, anchor, built) = fixture();
    let parent = anchor.parent().unwrap().to_owned();
    let fetch = || async { Ok(built.clone()) };
    let installation = install(&anchor, &anchor, "0.10.1", fetch, ready)
        .await
        .unwrap();
    assert_eq!(active(&anchor).unwrap(), Some(installation.clone()));
    assert_eq!(installation.ancestors().nth(3).unwrap(), parent);
    assert!(!anchor.join("headless-update.lock").exists());
    // The first host run of 0.10.1 still has to prove it.
    let state = health::load(&anchor).unwrap();
    assert_eq!(
        (state.from.as_str(), state.to.as_str()),
        (env!("SHELLFOX_VERSION"), "0.10.1")
    );
    assert_eq!((state.phase, state.previous), (Phase::Installing, None));

    // Once selected, a second install from the old root is refused rather than racing.
    let again = install(
        &anchor,
        &anchor,
        "0.10.1",
        || async { Ok(built.clone()) },
        ready,
    )
    .await;
    assert!(again.is_err());
    assert!(!anchor.join("headless-update.lock").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn a_new_version_that_does_not_run_is_never_selected() {
    let (_temp, anchor, built) = fixture();
    let broken = |_: &Path, _: &str| -> Result<()> { anyhow::bail!("exec format error") };
    let result = install(
        &anchor,
        &anchor,
        "0.10.1",
        || async { Ok(built.clone()) },
        broken,
    )
    .await;
    assert!(format!("{:#}", result.unwrap_err()).contains("exec format error"));
    assert!(!anchor.join(POINTER).exists());
    assert!(health::load(&anchor).is_none());
    // The verified download stays for the next attempt.
    assert!(built.is_file());
}

#[tokio::test(flavor = "current_thread")]
async fn failures_leave_the_pointer_and_no_staging_behind() {
    let temp = tempfile::tempdir().unwrap();
    let parent = normalize(temp.path());
    let anchor = parent.join(root_name());
    crate::headless_package::tests::fake_package(&anchor, "0.10.0");
    let bad = parent.join("bad-archive");
    std::fs::write(&bad, b"not an archive").unwrap();
    let result = install(
        &anchor,
        &anchor,
        "0.10.1",
        || async { Ok(bad.clone()) },
        ready,
    )
    .await;
    assert!(result.is_err());
    assert!(!anchor.join(POINTER).exists());
    let mut leftovers: Vec<_> = std::fs::read_dir(&parent)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    leftovers.sort();
    assert_eq!(
        leftovers,
        ["bad-archive".into(), std::ffi::OsString::from(root_name())]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_interrupted_download_selects_nothing() {
    let (_temp, anchor, _) = fixture();
    let dropped = || async { Err(anyhow::anyhow!("connection reset")) };
    let result = install(&anchor, &anchor, "0.10.1", dropped, ready).await;
    assert_eq!(Failure::of(&result.unwrap_err()), Failure::Offline);
    assert!(!anchor.join(POINTER).exists());
    assert!(!anchor.join("headless-update.lock").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn resume_selects_a_rolled_back_version_again() {
    let (_temp, anchor, built) = fixture();
    let installation = install(
        &anchor,
        &anchor,
        "0.10.1",
        || async { Ok(built.clone()) },
        ready,
    )
    .await
    .unwrap();
    health::rollback(&anchor, "host exited").unwrap();
    assert!(!anchor.join(POINTER).exists());
    let state = health::load(&anchor).unwrap();
    assert_eq!(reselect(&anchor, &state).unwrap(), installation);
    assert_eq!(active(&anchor).unwrap(), Some(installation));
    assert_eq!(health::load(&anchor).unwrap().phase, Phase::Installing);
}

#[test]
fn only_update_rollback_skips_forwarding() {
    let words = |w: &[&str]| w.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
    assert!(runs_in_place(&words(&["update", "--rollback"])));
    assert!(runs_in_place(&words(&["update", "--rollback", "--json"])));
    assert!(!runs_in_place(&words(&["update"])));
    assert!(!runs_in_place(&words(&["host", "run"])));
}

#[test]
fn assets_must_be_the_exact_release_download_with_a_digest() {
    let digest = "a".repeat(64);
    let name = crate::headless_package::asset_name("0.10.0");
    let url = format!("{RELEASES}/download/v0.10.0/{name}");
    let good = serde_json::json!({ "browser_download_url": url, "size": 10, "digest": format!("sha256:{digest}") });
    assert!(parse_asset(&good, "v0.10.0", &name).is_some());
    let mut moved = good.clone();
    moved["browser_download_url"] = "https://example.com/x".into();
    assert!(parse_asset(&moved, "v0.10.0", &name).is_none());
    let mut undigested = good;
    undigested["digest"] = serde_json::Value::Null;
    assert!(parse_asset(&undigested, "v0.10.0", &name).is_none());
    assert!(name.starts_with("shellfox-headless-0.10.0-"));
}
