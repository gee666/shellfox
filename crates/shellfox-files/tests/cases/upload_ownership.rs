use crate::support::Fixture;
use shellfox_files::*;
use uuid::Uuid;

#[test]
fn a_reopened_inbox_counts_earlier_uploads_but_never_replays_their_replies() {
    let f = Fixture::new();
    let root = f.root.join("inbox");
    let mut first = UploadInbox::open(&root, UploadLimits::default()).unwrap();
    let actor = UploadActor::new(
        super::streams::actor(),
        TerminalUploadIdentity {
            tab_id: Uuid::new_v4(),
            generation: Uuid::new_v4(),
            control_epoch: 1,
        },
        UploadEnvironment::Local,
    )
    .unwrap();
    let allow = |_: &UploadActor| Ok(());
    let start = first
        .begin(
            &actor,
            &BeginUpload {
                file_name: "kept".into(),
                size: 0,
            },
            &allow,
        )
        .unwrap();
    let id = UploadIdentity {
        upload_id: start.upload_id,
    };
    let completed = first.finish(&actor, &id, &allow, &LocalUploadPath).unwrap();
    first.dispose().unwrap();
    assert_eq!(
        first.sweep(&allow).unwrap_err().code,
        ErrorCode::AccessDenied
    );
    drop(first);
    for _ in 1..UPLOAD_ENTRIES {
        let directory = root.join(Uuid::new_v4().to_string());
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("earlier.txt"), "earlier").unwrap();
    }
    let mut second = UploadInbox::open(&root, UploadLimits::default()).unwrap();
    assert_eq!(second.usage().saved, UPLOAD_ENTRIES);
    // Only the run that saved an upload can answer a retried finish for it.
    assert_eq!(
        second
            .finish(&actor, &id, &allow, &LocalUploadPath)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let error = second
        .begin(
            &actor,
            &BeginUpload {
                file_name: "over-quota".into(),
                size: 0,
            },
            &allow,
        )
        .unwrap_err();
    assert_eq!(
        error.message,
        "Upload space full: delete old uploads or shorten 'Delete terminal uploads after'."
    );
    assert!(std::path::Path::new(&completed.path).is_file());
}
