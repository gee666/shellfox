use super::super::tests::{approval_owner, approve_peer};
use super::*;
use crate::native_metadata_fixture as native_metadata;
use crate::OwnerDispatcher;
use shellfox_remote::RemoteHost;
use shellfox_transport::incoming::PeerIdentity;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Reports a fixed host home, as the native capability projection does.
struct Home(String);
impl super::super::SourceFactsProjector for Home {
    fn project(
        &self,
        _: Arc<crate::activity::integration::SourceFacts>,
        _: ManagerFactsRequest,
    ) -> ManagerFactsFuture<'_> {
        Box::pin(async { Err(capability_unavailable("test")) })
    }
    fn project_capabilities(
        &self,
        _: Arc<crate::activity::integration::SourceFacts>,
        _: ManagerFactsRequest,
    ) -> ManagerFactsFuture<'_> {
        Box::pin(async {
            Ok(ManagerFactsResult {
                facts: Default::default(),
                profiles: None,
                home: Some(wire::Directory {
                    cwd: self.0.clone(),
                }),
            })
        })
    }
}

/// The phone's Files button on the sessions list asks for `~` with no session.
#[tokio::test]
async fn a_sessionless_home_listing_collects_and_opens_the_host_home() {
    let scratch = crate::tests::scratch();
    let home = shellfox_files::FileService::approved_full_account()
        .browser_existing(&shellfox_files::Location {
            path: scratch.path().to_str().unwrap().into(),
        })
        .unwrap()
        .path;
    std::fs::create_dir(Path::new(&home).join("docs")).unwrap();
    let approval_data = crate::tests::scratch();
    let mut owner = approval_owner(approval_data.path()).await;
    let metadata = native_metadata::Fixture::new();
    let peer = PeerIdentity {
        id: "n-home-files".into(),
        hostname: "offline".into(),
    };
    let (control, _store) = approve_peer(&owner, &metadata, &peer).await;
    let actor = control
        .authorize(&peer, wire::ClientId::new_v4(), 1)
        .unwrap();
    let mut service =
        Service::open_owned(scratch.path(), &std::env::current_exe().unwrap()).unwrap();
    let (client, receiver) = super::super::remote_channel();
    let mut state = RemoteState::new(Default::default(), None, None);
    actor
        .with_authorized(None, || {
            shellfox_remote::ServiceHost::dispatch(
                &mut state.bind(&mut service),
                OwnerCommand::Pair {
                    actor: actor.clone(),
                },
            )
        })
        .unwrap();
    let slot = Arc::new(super::super::SourceFactsProviderSlot::new(Arc::new(Home(
        home.clone(),
    ))));
    slot.install(service.source_facts_watch()).unwrap();
    let mut dispatcher = super::super::RemoteDispatcher::new(receiver, state)
        .with_facts_provider(slot, tokio::runtime::Handle::current());
    let mut listings = Vec::new();
    for path in ["~", "~/docs"] {
        let command = OwnerCommand::Execute {
            actor: actor.clone(),
            command: wire::RemoteCommand::ListFiles(wire::ListFiles {
                session_id: None,
                tab_id: None,
                path: path.into(),
                offset: 0,
            }),
        };
        let finished = AtomicBool::new(false);
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(
                async {
                    let result = client.request(command).await;
                    finished.store(true, Ordering::SeqCst);
                    result
                },
                async {
                    while !finished.load(Ordering::SeqCst) {
                        dispatcher.dispatch_one(&mut service);
                        tokio::task::yield_now().await;
                    }
                }
            )
        })
        .await
        .unwrap();
        listings.push(serde_json::from_value::<wire::files::FileList>(result.unwrap()).unwrap());
    }
    assert_eq!(listings[0].path, home);
    assert!(listings[0].entries.iter().any(|entry| entry.name == "docs"));
    assert_eq!(Path::new(&listings[1].path), Path::new(&home).join("docs"));
    service.shutdown().unwrap();
    drop(dispatcher);
    drop(service);
    owner.shutdown().await.unwrap();
}
