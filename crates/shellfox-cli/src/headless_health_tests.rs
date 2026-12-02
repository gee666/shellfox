use super::*;
use crate::headless_layout::{activate, arch, platform, root_name, POINTER};
use crate::headless_package::tests::fake_package;

/// An anchor at 0.10.0 with 0.10.1 installed beside it and selected.
fn updated() -> (tempfile::TempDir, PathBuf, State) {
    let temp = tempfile::tempdir().unwrap();
    let parent = layout::normalize(temp.path());
    let anchor = parent.join(root_name());
    fake_package(&anchor, "0.10.0");
    let installation = parent
        .join(format!(
            "shellfox-headless-0.10.1-{}-{}-Ab12",
            platform(),
            arch()
        ))
        .join("installation")
        .join(root_name());
    fake_package(&installation, "0.10.1");
    let installation = layout::normalize(&installation);
    activate(&anchor, &installation).unwrap();
    let state = State {
        from: "0.10.0".into(),
        to: "0.10.1".into(),
        previous: None,
        installation,
        phase: Phase::Installing,
        reason: None,
        attempts: 0,
    };
    save(&anchor, &state).unwrap();
    (temp, anchor, state)
}

#[test]
fn a_host_that_fails_to_start_selects_the_previous_version() {
    let (_temp, anchor, state) = updated();
    let notice = failed_start(&anchor, &state, &anyhow::anyhow!("listener failed"));
    assert!(
        !anchor.join(POINTER).exists(),
        "the anchor runs itself again"
    );
    assert!(
        notice.contains("could not start the host: listener failed"),
        "{notice}"
    );
    assert!(
        notice.contains("Shellfox 0.10.0 is selected again"),
        "{notice}"
    );
    assert!(
        notice.ends_with("run: shellfox update --resume"),
        "{notice}"
    );
    let saved = load(&anchor).unwrap();
    assert_eq!(saved.phase, Phase::RolledBack);
    assert_eq!(saved.reason.as_deref(), Some("listener failed"));
}

#[test]
fn a_fixable_startup_error_keeps_the_new_version() {
    let (_temp, anchor, state) = updated();
    let error = anyhow::anyhow!("refused").context(StartupError::DataDirUnexpectedItems {
        root: "/data".into(),
        items: vec!["uploads".into()],
    });
    let notice = failed_start(&anchor, &state, &error);
    assert!(notice.contains("0.10.1 stays selected"), "{notice}");
    assert!(anchor.join(POINTER).exists());
    assert_eq!(load(&anchor).unwrap().phase, Phase::Installing);
}

#[test]
fn rollback_goes_to_the_recorded_previous_version() {
    let (_temp, anchor, mut state) = updated();
    // 0.10.1 replaced by 0.10.2 later: going back selects 0.10.1, not the anchor.
    let previous = state.installation.clone();
    state.previous = Some(previous.clone());
    state.to = "0.10.2".into();
    save(&anchor, &state).unwrap();
    layout::select(&anchor, None).unwrap();
    assert_eq!(rollback(&anchor, "manual").unwrap(), "0.10.1");
    assert_eq!(layout::active(&anchor).unwrap(), Some(previous));
}

#[test]
fn rollback_without_a_record_selects_the_original_version() {
    let (_temp, anchor, _) = updated();
    clear(&anchor);
    assert_eq!(rollback(&anchor, "manual").unwrap(), "0.10.0");
    assert!(!anchor.join(POINTER).exists());
    assert!(load(&anchor).is_none());
}

#[test]
fn runs_that_closed_silently_twice_stop_the_host_and_select_the_previous_version() {
    let (_temp, anchor, state) = updated();
    for attempt in 1..=SILENT_FAILURES {
        let state = load(&anchor).unwrap();
        counted(&anchor, state, || panic!("no stop yet")).unwrap();
        assert_eq!(load(&anchor).unwrap().attempts, attempt);
    }
    // A host that could not be stopped keeps this version selected.
    let refused = counted(&anchor, load(&anchor).unwrap(), || anyhow::bail!("busy"));
    assert!(refused.is_err() && anchor.join(POINTER).exists());
    let mut stopped = false;
    let error = counted(&anchor, load(&anchor).unwrap(), || {
        stopped = true;
        Ok(())
    })
    .unwrap_err()
    .to_string();
    assert!(stopped && !anchor.join(POINTER).exists());
    assert!(
        error.contains("the new version closed unexpectedly"),
        "{error}"
    );
    let saved = load(&anchor).unwrap();
    assert_eq!((saved.phase, saved.attempts), (Phase::RolledBack, 0));
    assert_eq!(saved.to, state.to);
}

#[test]
fn an_explained_failure_resets_the_silent_count() {
    let (_temp, anchor, state) = updated();
    counted(&anchor, state.clone(), || Ok(())).unwrap();
    let error = anyhow::Error::new(StartupError::OtherVersionRunning);
    failed_start(&anchor, &load(&anchor).unwrap(), &error);
    assert_eq!(load(&anchor).unwrap().attempts, 0);
}

#[test]
fn a_requested_stop_before_ready_resets_the_silent_count() {
    let (_temp, anchor, state) = updated();
    counted(&anchor, state, || Ok(())).unwrap();
    let state = load(&anchor).unwrap();
    assert_eq!(state.attempts, 1);
    // Ctrl+C, SIGTERM or a service stop before ready ends `host run` with Ok.
    assert_eq!(ended(&anchor, &state, &Ok(0)), None);
    let saved = load(&anchor).unwrap();
    assert_eq!((saved.phase, saved.attempts), (Phase::Installing, 0));
    assert!(anchor.join(POINTER).exists());
}
