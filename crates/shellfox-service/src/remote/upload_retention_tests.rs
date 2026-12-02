use super::tests::{approval_owner, approve_peer, dispatch};
use super::*;
use crate::native_metadata_fixture as native_metadata;
use shellfox_transport::incoming::PeerIdentity;

#[tokio::test]
async fn a_peer_sets_and_reads_the_host_upload_retention_outside_the_settings_dto() {
    let data = crate::tests::scratch();
    let approval_data = crate::tests::scratch();
    let mut owner = approval_owner(approval_data.path()).await;
    let metadata = native_metadata::Fixture::new();
    let peer = PeerIdentity {
        id: "n-upload-retention".into(),
        hostname: "phone".into(),
    };
    let (approvals, _store) = approve_peer(&owner, &metadata, &peer).await;
    let actor = approvals
        .authorize(&peer, wire::ClientId::new_v4(), 1)
        .unwrap();
    let mut service = Service::open_owned(data.path(), &std::env::current_exe().unwrap()).unwrap();
    let mut state = RemoteState::new(Default::default(), None, None);
    dispatch(
        &mut service,
        &mut state,
        OwnerCommand::Pair {
            actor: actor.clone(),
        },
    )
    .await
    .unwrap();
    let set = |hours| OwnerCommand::Execute {
        actor: actor.clone(),
        command: RemoteCommand::SetUploadDeleteHours(wire::SetUploadDeleteHours { hours }),
    };
    let get = OwnerCommand::Execute {
        actor: actor.clone(),
        command: RemoteCommand::GetUploadDeleteHours(wire::GetUploadDeleteHours {}),
    };
    let saved = dispatch(&mut service, &mut state, set(168)).await.unwrap();
    assert_eq!(saved, serde_json::json!({"hours": 168}));
    assert_eq!(
        service
            .host()
            .global_settings()
            .unwrap()
            .upload_delete_hours,
        168
    );
    let read = dispatch(&mut service, &mut state, get).await.unwrap();
    assert_eq!(read, serde_json::json!({"hours": 168}));
    // Peers that predate the field parse settings strictly, so it never travels in them.
    let settings = dispatch(
        &mut service,
        &mut state,
        OwnerCommand::Execute {
            actor: actor.clone(),
            command: RemoteCommand::SetTerminalEnv(wire::SetTerminalEnv { env: vec![] }),
        },
    )
    .await
    .unwrap();
    assert!(settings.get("uploadDeleteHours").is_none());
    let saved = dispatch(&mut service, &mut state, set(0)).await.unwrap();
    assert_eq!(saved, serde_json::json!({"hours": 0}));
    assert_eq!(
        dispatch(&mut service, &mut state, set(721))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
    service.shutdown().unwrap();
    owner.shutdown().await.unwrap();
}
