use super::*;

#[test]
fn digest_is_lowercase_hex() {
    assert_eq!(hex(&[0x00, 0xab, 0x7f]), "00ab7f");
}

#[test]
fn owner_marker_round_trips_and_rejects_garbage() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("tmp");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    assert_eq!(recorded_owner(directory.path()), None);
    let owner: LaunchOwnerFence = "12345678-1234-4234-8234-123456789abc".parse().unwrap();
    record_owner(directory.path(), owner).unwrap();
    assert_eq!(recorded_owner(directory.path()), Some(owner));
    std::fs::write(directory.path().join(OWNER_MARKER), "not a fence").unwrap();
    assert_eq!(recorded_owner(directory.path()), None);
}

#[test]
fn missing_cli_fails_at_once_and_names_the_cli() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("tmp");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let executable = directory.path().join(if cfg!(windows) {
        "shellfox.exe"
    } else {
        "shellfox"
    });
    let config = HostEndpointConfig {
        data_dir: directory.path().join("data"),
        helper: directory.path().join("helper"),
        helper_sha256: [0; 32],
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let began = Instant::now();
    let Err(error) = start_and_discover(&runtime, &executable, &[], &[], &config, false) else {
        panic!("a host started without its CLI");
    };
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "retried a missing CLI for {:?}",
        began.elapsed()
    );
    assert!(
        format!("{error:#}").contains("shellfox-cli"),
        "unclear error: {error:#}"
    );
    assert_eq!(
        StartupError::find(&error).map(StartupError::code),
        Some("INSTALL_BROKEN")
    );
    assert!(!config.data_dir.exists());
}

#[test]
fn the_host_line_is_parsed_back_into_its_typed_error() {
    let typed = StartupError::DataDirUnexpectedItems {
        root: "/d".into(),
        items: vec!["notes.txt".into()],
    };
    let error = failed(&typed.to_line(), Path::new("/d"));
    assert_eq!(StartupError::find(&error), Some(&typed));
    let older = failed("The data folder is broken", Path::new("/d"));
    assert!(matches!(
        StartupError::find(&older),
        Some(StartupError::Internal { detail, .. }) if detail == "The data folder is broken"
    ));
}

#[test]
fn a_host_without_a_window_gets_the_full_discovery_budget_when_it_owns_the_lock() {
    let root = Path::new("/data");
    let soon = Instant::now();
    let deadline = soon + Duration::from_secs(27);
    let occupied = StartupError::HostAlreadyRunning { root: root.into() };
    assert_eq!(
        discovery_deadline(&failed(&occupied.to_line(), root), soon, deadline),
        deadline
    );
    assert_eq!(
        discovery_deadline(&failed("startup failed", root), soon, deadline),
        soon
    );
}

#[test]
fn every_waiting_window_sees_the_typed_failure_or_the_quit() {
    let typed = StartupError::OtherVersionRunning;
    let error = StartFailure::new(&anyhow::Error::new(typed.clone())).error();
    assert_eq!(StartupError::find(&error), Some(&typed));
    let quit = StartFailure::new(&crate::data_repair::Declined.into()).error();
    assert!(quit.is::<crate::data_repair::Declined>());
}

/// Cleanup asks this from inside its runtime after a failed start.
#[test]
fn serving_runs_inside_a_runtime_and_finds_no_host_in_a_missing_dir() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("tmp");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let config = HostEndpointConfig {
        data_dir: directory.path().join("data"),
        helper: directory.path().join("helper"),
        helper_sha256: [0; 32],
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert!(!runtime.block_on(serving(&config)));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_host_scope_survives_oom_kills_of_its_members() {
    let arguments = platform::scope_arguments(&uuid::Uuid::nil());
    assert!(arguments.contains(&"--property=OOMPolicy=continue".to_owned()));
    assert!(arguments.contains(&"--scope".to_owned()) && arguments.contains(&"--user".to_owned()));
    assert_eq!(arguments.last().map(String::as_str), Some("--"));
}
