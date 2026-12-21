//! What a peer sees and may do around subtabs it can't see: Administrator
//! tabs stay local-only, and their subtabs hang from the nearest visible tab.
use super::*;
use shellfox_core::{AddTab, CreateSession, ProfileId, TabId};

struct Family {
    session: SessionId,
    root: TabId,
    admin: TabId,
    below_admin: TabId,
    sibling: TabId,
}

/// root > admin (Administrator) > below_admin, and root > sibling.
fn family(service: &Service, cwd: &str) -> Family {
    let created = service
        .host()
        .create_session(CreateSession {
            request_id: SessionId::new(),
            title: None,
            cwd: cwd.into(),
            profile_id: ProfileId::default(),
        })
        .unwrap();
    let session = created.sessions[0].id;
    let root = created.sessions[0].tabs[0].id;
    let add = |parent, profile: &str| {
        let input = AddTab {
            title: None,
            cwd: None,
            profile_id: ProfileId::new(profile).unwrap(),
            parent_id: Some(parent),
        };
        let added = service.host().add_tab(session, input).unwrap();
        added.selection.tab_id.unwrap()
    };
    let admin = add(root, crate::ADMIN_POWERSHELL_PROFILE);
    let below_admin = add(admin, "login-shell");
    let sibling = add(root, "login-shell");
    Family {
        session,
        root,
        admin,
        below_admin,
        sibling,
    }
}

fn close(tab: TabId) -> RemoteCommand {
    RemoteCommand::CloseTab(wire::CloseTab {
        tab_id: tab,
        generation: shellfox_core::Generation::new(),
    })
}

#[test]
fn links_skip_hidden_tabs_and_closing_over_one_is_refused() {
    let data = crate::tests::scratch();
    let mut service = Service::open_owned(data.path(), &std::env::current_exe().unwrap()).unwrap();
    let f = family(&service, &data.path().to_string_lossy());
    let mut state = RemoteState::new(Default::default(), None, None);
    let remote = state.bind(&mut service);

    let links: wire::TabParents =
        serde_json::from_value(remote.visible_tab_parents().unwrap()).unwrap();
    let links: Vec<_> = links
        .tabs
        .iter()
        .map(|link| (link.tab_id, link.parent_id))
        .collect();
    assert_eq!(links, [(f.below_admin, f.root), (f.sibling, f.root)]);

    // Closing root would close the Administrator tab under it.
    let refused = remote.authorize_profiles(&close(f.root)).unwrap_err();
    assert_eq!(refused.code, ErrorCode::AccessDenied);
    assert_eq!(
        refused.message,
        "This terminal has subtabs that can only be closed on the host."
    );
    assert!(remote.authorize_profiles(&close(f.admin)).is_err());
    remote.authorize_profiles(&close(f.sibling)).unwrap();
    remote.authorize_profiles(&close(f.below_admin)).unwrap();
    service.shutdown().unwrap();
}

#[test]
fn a_peer_cannot_add_a_subtab_under_a_tab_it_cannot_see() {
    let data = crate::tests::scratch();
    let mut service = Service::open_owned(data.path(), &std::env::current_exe().unwrap()).unwrap();
    let f = family(&service, &data.path().to_string_lossy());
    let mut state = RemoteState::new(Default::default(), None, None);
    let mut remote = state.bind(&mut service);
    let add = |parent| wire::AddTab {
        session_id: f.session,
        title: None,
        profile_id: None,
        cwd: None,
        parent_id: Some(parent),
    };
    for parent in [f.admin, TabId::new()] {
        let refused = remote.add_tab(add(parent)).unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotFound);
        assert_eq!(refused.message, "Parent tab not found.");
    }
    let tabs = service.host().snapshot().unwrap().sessions[0].tabs.len();
    assert_eq!(tabs, 4, "nothing was added");
    service.shutdown().unwrap();
}
