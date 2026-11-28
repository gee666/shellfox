use super::*;

fn every() -> Vec<StartupError> {
    let path = PathBuf::from("/data/host");
    let detail = String::from("denied");
    vec![
        StartupError::DataDirUnexpectedItems {
            root: path.clone(),
            items: vec!["notes.txt".into()],
        },
        StartupError::DataDirLinked { path: path.clone() },
        StartupError::DataDirItemInvalid {
            root: path.clone(),
            item: "uploads".into(),
        },
        StartupError::DataDirUnsupported {
            path: path.clone(),
            reason: UnsupportedReason::NotLocal,
        },
        StartupError::DataDirUnsafeParent { path: path.clone() },
        StartupError::DataDirNotPrivate {
            path: path.clone(),
            detail: detail.clone(),
        },
        StartupError::DataDirInaccessible {
            path: path.clone(),
            detail: detail.clone(),
        },
        StartupError::DataDirChanged { path: path.clone() },
        StartupError::HostAlreadyRunning { root: path.clone() },
        StartupError::OtherVersionRunning,
        StartupError::InstallBroken {
            path: path.clone(),
            detail: detail.clone(),
        },
        StartupError::StorageNewer { path: path.clone() },
        StartupError::StorageFailed {
            path: path.clone(),
            detail: detail.clone(),
        },
        StartupError::EndpointFailed {
            path: path.clone(),
            detail: detail.clone(),
        },
        StartupError::RemoteFailed {
            detail: detail.clone(),
        },
        StartupError::CleanupPending { root: path.clone() },
        StartupError::Internal { detail, logs: path },
    ]
}

#[test]
fn the_stable_code_is_the_wire_tag_and_every_line_round_trips() {
    for error in every() {
        let json: serde_json::Value = serde_json::to_value(&error).unwrap();
        assert_eq!(json["code"], error.code());
        assert_eq!(
            StartupError::from_line(&error.to_line()),
            Some(error.clone())
        );
        assert!(!error.message().is_empty() && !error.advice().is_empty());
    }
}

#[test]
fn the_wire_shape_is_frozen() {
    let error = StartupError::DataDirUnexpectedItems {
        root: "/data/host".into(),
        items: vec!["a".into(), "b".into()],
    };
    assert_eq!(
        error.to_line(),
        r#"shellfox-startup-error {"code":"DATA_DIR_UNEXPECTED_ITEMS","root":"/data/host","items":["a","b"]}"#
    );
    assert_eq!(StartupError::EXIT_CODE, 3);
}

#[test]
fn foreign_or_invalid_lines_are_rejected() {
    for line in [
        "The Shellfox host did not start",
        r#"shellfox-startup-error {"code":"NOPE"}"#,
        r#"shellfox-startup-error {"code":"DATA_DIR_CHANGED","path":"/d","extra":1}"#,
        r#"shellfox-startup-error {"code":"DATA_DIR_UNEXPECTED_ITEMS","root":"/d","items":[]}"#,
        r#"shellfox-startup-error {"code":"DATA_DIR_UNEXPECTED_ITEMS","root":"/d","items":["../x"]}"#,
        r#"shellfox-startup-error {"code":"DATA_DIR_ITEM_INVALID","root":"/d","item":"a/b"}"#,
    ] {
        assert_eq!(StartupError::from_line(line), None, "{line}");
    }
}

#[test]
fn only_build_faults_are_not_recoverable_in_place() {
    let faults: Vec<_> = every()
        .into_iter()
        .filter(|error| !error.recoverable())
        .map(|error| error.code())
        .collect();
    assert_eq!(
        faults,
        [
            "INSTALL_BROKEN",
            "STORAGE_FAILED",
            "ENDPOINT_FAILED",
            "REMOTE_FAILED",
            "INTERNAL"
        ]
    );
}

#[test]
fn the_message_names_the_items_and_counts_the_rest() {
    let error = StartupError::DataDirUnexpectedItems {
        root: "/d".into(),
        items: (1..=7).map(|n| format!("f{n}")).collect(),
    };
    assert!(error.message().contains(
        "items Shellfox did not create: f1, f2, f3, f4, f5 and 2 more. Nothing was changed."
    ));
}

#[test]
fn tagging_keeps_the_first_typed_cause_and_the_original_error() {
    #[derive(Debug)]
    struct Marker;
    impl std::fmt::Display for Marker {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("marker")
        }
    }
    impl std::error::Error for Marker {}
    let inner = StartupError::OtherVersionRunning;
    let error = StartupError::tag(anyhow::Error::new(Marker).context(inner.clone()), |_| {
        StartupError::RemoteFailed { detail: "x".into() }
    });
    assert_eq!(StartupError::find(&error), Some(&inner));
    let tagged = StartupError::tag(anyhow::Error::new(Marker), |error| {
        StartupError::RemoteFailed {
            detail: detail(error),
        }
    });
    assert!(tagged.is::<Marker>());
    assert_eq!(StartupError::find(&tagged).unwrap().code(), "REMOTE_FAILED");
}
