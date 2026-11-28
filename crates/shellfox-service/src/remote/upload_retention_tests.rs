use super::tests::{approval_owner, approve_peer, dispatch};
use super::*;
use crate::native_metadata_fixture as native_metadata;
use shellfox_transport::incoming::PeerIdentity;

#[tokio::test]
async fn a_peer_sets_the_host_upload_retention_and_reads_it_back() {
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
    let saved = dispatch(&mut service, &mut state, set(168)).await.unwrap();
    assert_eq!(saved["uploadDeleteHours"], 168);
    assert_eq!(
        service
            .host()
            .global_settings()
            .unwrap()
            .upload_delete_hours,
        168
    );
    let saved = dispatch(&mut service, &mut state, set(0)).await.unwrap();
    assert_eq!(saved["uploadDeleteHours"], 0);
    // The default is left out, so peers that predate the field still read the settings.
    let saved = dispatch(&mut service, &mut state, set(24)).await.unwrap();
    assert!(saved.get("uploadDeleteHours").is_none());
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
