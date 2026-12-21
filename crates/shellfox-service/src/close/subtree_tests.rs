//! Closing a tab takes its subtabs; a shell that exits takes only its own tab.
use super::*;
use crate::tests::scratch;
use shellfox_core::{AddTab, CreateSession, ProfileId};

/// A session with root > child > grandchild and a second top-level tab, each
/// with a registered runtime. The test binary is no PTY supervisor, so every
/// start fails, but its runtime stays registered until a close stops it.
fn family(service: &mut Service, cwd: &str) -> [TabId; 4] {
    let profile_id = ProfileId::new("cmd").unwrap();
    let created = service
        .host()
        .create_session(CreateSession {
            request_id: SessionId::new(),
            title: None,
            cwd: cwd.into(),
            profile_id: profile_id.clone(),
        })
        .unwrap();
    let session = created.sessions[0].id;
    let root = created.sessions[0].tabs[0].id;
    let add = |parent| {
        let input = AddTab {
            title: None,
            cwd: None,
            profile_id: profile_id.clone(),
            parent_id: parent,
        };
        let added = service.host().add_tab(session, input).unwrap();
        added.selection.tab_id.unwrap()
    };
    let child = add(Some(root));
    let grandchild = add(Some(child));
    let other = add(None);
    let tabs = [root, child, grandchild, other];
    for tab in tabs {
        assert!(service.attach(tab, 1, false).is_err());
    }
    assert_eq!(service.active_terminals(), 4);
    tabs
}

fn identity(service: &Service, tab: TabId) -> TerminalIdentity {
    TerminalIdentity {
        tab_id: tab,
        generation: service.terminals[&tab].runtime.identity().generation,
    }
}

fn saved(service: &Service) -> Vec<(TabId, Option<TabId>)> {
    service.host().snapshot().unwrap().sessions[0]
        .tabs
        .iter()
        .map(|tab| (tab.id, tab.parent_id))
        .collect()
}

#[test]
fn closing_a_tab_stops_every_runtime_in_its_subtree() {
    let data = scratch();
    let mut service = Service::open_owned(data.path(), &std::env::current_exe().unwrap()).unwrap();
    let [root, child, grandchild, other] = family(&mut service, &data.path().to_string_lossy());

    service
        .close_now(CloseTarget::Terminal(identity(&service, root)))
        .unwrap();
    assert_eq!(saved(&service), [(other, None)]);
    for tab in [root, child, grandchild] {
        assert!(!service.terminals.contains_key(&tab), "{tab} still runs");
    }
    assert!(service.terminals.contains_key(&other));
    service.shutdown().unwrap();
}

#[test]
fn a_parent_shell_that_exits_leaves_its_subtabs_running() {
    let data = scratch();
    let mut service = Service::open_owned(data.path(), &std::env::current_exe().unwrap()).unwrap();
    let [root, child, grandchild, other] = family(&mut service, &data.path().to_string_lossy());

    // `remove_exited_tabs` closes an exited shell with this target.
    service
        .close_now(CloseTarget::Exited(identity(&service, child)))
        .unwrap();
    assert_eq!(
        saved(&service),
        [(root, None), (grandchild, Some(root)), (other, None)]
    );
    assert!(!service.terminals.contains_key(&child));
    for tab in [root, grandchild, other] {
        assert!(service.terminals.contains_key(&tab), "{tab} was stopped");
    }
    service.shutdown().unwrap();
}
