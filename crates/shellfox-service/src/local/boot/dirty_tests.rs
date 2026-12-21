use super::*;
use crate::{ActivityShutdownState, OwnerDispatcher, Service};
use shellfox_core::{CreateSession, ProfileId, SessionId};
use shellfox_transport::{HostOwnership, OwnershipDecision, VerifiedHelper};
use std::path::PathBuf;
use tokio::sync::oneshot;

#[tokio::test(flavor = "current_thread")]
async fn guard_clean_resources_preserve_actor_dirty_warning_after_go_cleanup() {
    struct Dirty {
        cwd: String,
        wake: crate::OwnerWakeSlot,
        request: oneshot::Receiver<oneshot::Sender<()>>,
    }
    impl OwnerDispatcher for Dirty {
        fn bind_wake(&mut self, wake: crate::OwnerWake) {
            self.wake.bind(wake);
        }
        fn dispatch_one(&mut self, service: &mut Service) {
            let Ok(done) = self.request.try_recv() else {
                return;
            };
            let snapshot = service
                .host()
                .create_session(CreateSession {
                    request_id: SessionId::new(),
                    title: None,
                    cwd: self.cwd.clone(),
                    profile_id: ProfileId::new("cmd").unwrap(),
                })
                .unwrap();
            service
                .activity
                .persistence
                .touch(snapshot.sessions[0].id, 1)
                .unwrap();
            service.ownership_lost.cancel();
            done.send(()).unwrap();
        }
    }
    let root =
        std::fs::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tmp")).unwrap();
    let data = tempfile::Builder::new()
        .prefix("native-dirty-guard-")
        .tempdir_in(root)
        .unwrap();
    let (path, digest) = crate::tests::helper();
    let private = PrivateDirectory::plan(data.path(), &path, digest, true).unwrap();
    let directory = shellfox_transport::normalize_private_path(data.path()).unwrap();
    let mut guard = BootGuard::new(private).unwrap();
    assert!(matches!(
        guard
            .preparation
            .acquire(&mut guard.private, &guard.server.stop)
            .await
            .unwrap(),
        OwnershipDecision::Acquired
    ));
    let wake = crate::OwnerWakeSlot::default();
    let (trigger, request) = oneshot::channel();
    guard
        .start(Dirty {
            cwd: directory.to_string_lossy().into_owned(),
            wake: wake.clone(),
            request,
        })
        .await
        .unwrap();
    // Dispatch can start before endpoint activation. Lose ownership only after boot.
    let (done, lost) = oneshot::channel();
    trigger.send(done).unwrap();
    wake.notify();
    tokio::time::timeout(Duration::from_secs(15), lost)
        .await
        .expect("owner did not process the ownership loss")
        .unwrap();
    let stages = std::sync::Mutex::new(Vec::new());
    let outcome = guard
        .cleanup(&|status| stages.lock().unwrap().push(status))
        .await;
    assert_eq!(
        outcome.activity,
        ActivityShutdownState::DirtyAfterOwnershipLoss {
            pending_sessions: 1
        }
    );
    assert_eq!(
        stages.lock().unwrap().last(),
        Some(&LocalBootStatus::NoOwnerClean)
    );
    assert!(guard.actor.is_none() && guard.remote.is_none() && guard.listener.is_none());
    guard
        .preparation
        .cleanup()
        .await
        .expect("same original scope confirms cleanup");
    assert!(!data.path().join("rust-service-v1/endpoint.json").exists());
    assert_eq!(
        guard.endpoint_report().artifact_disposition(),
        crate::EndpointArtifactDisposition::Deleted
    );
    let verified = VerifiedHelper::new(path, digest).unwrap();
    let mut again = HostOwnership::acquire(&verified, &directory)
        .await
        .unwrap()
        .expect("confirmed resource release");
    again.shutdown_confirmed().await.unwrap();
}
