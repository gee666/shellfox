use super::*;
use shellfox_core::{Preferences, ProfileId, Tab};

fn session() -> Session {
    let id = SessionId::new();
    Session {
        id,
        title: "Window fixture".into(),
        cwd: "/fixture".into(),
        created_at: "2025-01-01T00:00:00Z".into(),
        updated_at: "2025-01-01T00:00:00Z".into(),
        settled_at: None,
        pinned_at: None,
        env: vec![],
        tabs: (0..3)
            .map(|ordinal| Tab {
                id: TabId::new(),
                session_id: id,
                title: format!("Tab {ordinal}"),
                use_process_title: false,
                cwd: "/fixture".into(),
                ordinal,
                parent_id: None,
                created_at: "2025-01-01T00:00:00.000Z".into(),
                profile_id: ProfileId::default(),
                wsl_launch: None,
            })
            .collect(),
    }
}
fn snapshot() -> Snapshot {
    let sessions = vec![session(), session()];
    let selection = Selection {
        session_id: Some(sessions[0].id),
        tab_id: Some(sessions[0].tabs[0].id),
    };
    Snapshot {
        revision: 1,
        sessions,
        preferences: Preferences::default(),
        selection,
    }
}
#[test]
fn another_windows_global_recent_never_changes_local_selection_or_epoch() {
    let mut snapshot = snapshot();
    let mut a = WindowSelection::new(InitialSelection::Recent);
    let mut b = WindowSelection::new(InitialSelection::Session(snapshot.sessions[1].id));
    a.accept_snapshot(&snapshot);
    b.accept_snapshot(&snapshot);
    let a_selection = a.selected().clone();
    let a_epoch = a.epoch();
    let b_tab = snapshot.sessions[1].tabs[2].id;
    assert!(b.select_tab(&snapshot, snapshot.sessions[1].id, b_tab));
    snapshot.selection = b.selected().clone();
    snapshot.revision += 1;
    a.accept_snapshot(&snapshot);
    b.accept_snapshot(&snapshot);
    assert_eq!(*a.selected(), a_selection);
    assert_eq!(a.epoch(), a_epoch);
    assert_eq!(b.selected().tab_id, Some(b_tab));
}
#[test]
fn explicit_new_window_session_uses_private_active_tabs_and_missing_saved_tab_is_blank() {
    let snapshot = snapshot();
    let first = &snapshot.sessions[0];
    let second = &snapshot.sessions[1];
    let mut selection = WindowSelection::new(InitialSelection::Session(second.id));
    selection.accept_snapshot(&snapshot);
    assert_eq!(selection.selected().session_id, Some(second.id));
    selection.select_tab(&snapshot, second.id, second.tabs[2].id);
    selection.select_session(&snapshot, first.id);
    selection.select_session(&snapshot, second.id);
    assert_eq!(selection.selected().tab_id, Some(second.tabs[2].id));
    let mut missing = WindowSelection::new(InitialSelection::Tab {
        session: first.id,
        tab: TabId::new(),
    });
    missing.accept_snapshot(&snapshot);
    assert_eq!(*missing.selected(), Selection::default());
    let mut empty = WindowSelection::new(InitialSelection::Empty);
    empty.accept_snapshot(&snapshot);
    assert_eq!(*empty.selected(), Selection::default());
}
#[test]
fn left_then_right_after_close_and_late_close_never_steals_newer_selection() {
    let snapshot = snapshot();
    let session = &snapshot.sessions[0];
    let mut selection = WindowSelection::new(InitialSelection::Recent);
    selection.accept_snapshot(&snapshot);
    selection.select_tab(&snapshot, session.id, session.tabs[1].id);
    let epoch = selection.epoch();
    assert!(selection.tab_closed(session.id, &session.tab_tree(), session.tabs[1].id, epoch));
    assert_eq!(selection.selected().tab_id, Some(session.tabs[0].id));
    let epoch = selection.epoch();
    let mut after_first_close = session.clone();
    after_first_close.tabs.remove(1);
    let tree = after_first_close.tab_tree();
    assert!(selection.tab_closed(session.id, &tree, session.tabs[0].id, epoch));
    assert_eq!(selection.selected().tab_id, Some(session.tabs[2].id));
    let epoch = selection.epoch();
    selection.select_session(&snapshot, snapshot.sessions[1].id);
    assert!(!selection.tab_closed(session.id, &tree, session.tabs[2].id, epoch));
    assert_eq!(
        selection.selected().session_id,
        Some(snapshot.sessions[1].id)
    );
}
#[test]
fn deletion_repairs_local_selection_and_old_snapshots_are_ignored() {
    let mut snapshot = snapshot();
    let old = snapshot.clone();
    let mut selection = WindowSelection::new(InitialSelection::Recent);
    selection.accept_snapshot(&snapshot);
    snapshot.sessions[0].tabs.remove(0);
    snapshot.revision += 1;
    selection.accept_snapshot(&snapshot);
    assert_eq!(
        selection.selected().tab_id,
        Some(snapshot.sessions[0].tabs[0].id)
    );
    snapshot.sessions.remove(0);
    snapshot.revision += 1;
    selection.accept_snapshot(&snapshot);
    assert_eq!(
        selection.selected().session_id,
        Some(snapshot.sessions[0].id)
    );
    assert!(!selection.accept_snapshot(&old));
    assert_eq!(
        selection.selected().session_id,
        Some(snapshot.sessions[0].id)
    );
}
/// tabs[0] ─┬ tabs[1]
///          └ tabs[2]
fn with_subtabs(mut snapshot: Snapshot) -> Snapshot {
    let tabs = &mut snapshot.sessions[0].tabs;
    let parent = tabs[0].id;
    tabs[1].parent_id = Some(parent);
    tabs[2].parent_id = Some(parent);
    snapshot
}
#[test]
fn closing_a_subtab_tree_selects_the_closed_tabs_successor() {
    let snapshot = with_subtabs(snapshot());
    let session = &snapshot.sessions[0];
    let tree = session.tab_tree();
    let mut selection = WindowSelection::new(InitialSelection::Recent);
    selection.accept_snapshot(&snapshot);
    selection.select_tab(&snapshot, session.id, session.tabs[1].id);
    assert!(selection.tab_closed(session.id, &tree, session.tabs[1].id, selection.epoch()));
    assert_eq!(selection.selected().tab_id, Some(session.tabs[2].id));
    assert!(selection.tab_closed(session.id, &tree, session.tabs[2].id, selection.epoch()));
    assert_eq!(selection.selected().tab_id, Some(session.tabs[1].id));
    selection.select_tab(&snapshot, session.id, session.tabs[0].id);
    assert!(selection.tab_closed(session.id, &tree, session.tabs[0].id, selection.epoch()));
    assert_eq!(selection.selected().tab_id, None);
}
#[test]
fn a_vanished_subtab_hands_selection_to_a_sibling_then_its_parent() {
    let mut snapshot = with_subtabs(snapshot());
    let ids: Vec<_> = snapshot.sessions[0].tabs.iter().map(|tab| tab.id).collect();
    let session = snapshot.sessions[0].id;
    let mut selection = WindowSelection::new(InitialSelection::Recent);
    selection.accept_snapshot(&snapshot);
    selection.select_tab(&snapshot, session, ids[2]);
    snapshot.sessions[0].tabs.remove(2);
    snapshot.revision += 1;
    selection.accept_snapshot(&snapshot);
    assert_eq!(selection.selected().tab_id, Some(ids[1]));
    snapshot.sessions[0].tabs.remove(1);
    snapshot.revision += 1;
    selection.accept_snapshot(&snapshot);
    assert_eq!(selection.selected().tab_id, Some(ids[0]));
}
#[test]
fn closing_the_selections_parent_selects_the_parents_sibling() {
    let mut snapshot = snapshot();
    let tabs = &mut snapshot.sessions[0].tabs;
    let mut extra = tabs[2].clone();
    extra.id = TabId::new();
    tabs.push(extra);
    // tabs[0] ─┬ tabs[1] ─ tabs[3]
    //          └ tabs[2]
    let ids: Vec<_> = tabs.iter().map(|tab| tab.id).collect();
    tabs[1].parent_id = Some(ids[0]);
    tabs[2].parent_id = Some(ids[0]);
    tabs[3].parent_id = Some(ids[1]);
    let session = snapshot.sessions[0].id;
    let mut selection = WindowSelection::new(InitialSelection::Recent);
    selection.accept_snapshot(&snapshot);
    selection.select_tab(&snapshot, session, ids[3]);
    snapshot.sessions[0]
        .tabs
        .retain(|tab| tab.id != ids[1] && tab.id != ids[3]);
    snapshot.revision += 1;
    selection.accept_snapshot(&snapshot);
    assert_eq!(selection.selected().tab_id, Some(ids[2]));
}
#[test]
fn a_session_opens_on_its_first_top_level_tab_and_recalls_recent_subtabs() {
    let mut snapshot = with_subtabs(snapshot());
    let session = &mut snapshot.sessions[0];
    let ids: Vec<_> = session.tabs.iter().map(|tab| tab.id).collect();
    // The flat order may start with a subtab.
    session.tabs.swap(0, 1);
    let id = session.id;
    let mut selection = WindowSelection::new(InitialSelection::Session(id));
    selection.accept_snapshot(&snapshot);
    assert_eq!(selection.selected().tab_id, Some(ids[0]));
    let children = [ids[1], ids[2]];
    assert_eq!(selection.recent_tab(id, &children), None);
    selection.select_tab(&snapshot, id, ids[2]);
    selection.select_tab(&snapshot, id, ids[0]);
    assert_eq!(selection.recent_tab(id, &children), Some(ids[2]));
    selection.select_tab(&snapshot, id, ids[1]);
    selection.select_tab(&snapshot, id, ids[0]);
    assert_eq!(selection.recent_tab(id, &children), Some(ids[1]));
}
#[test]
fn remembered_tabs_are_bounded_and_pruned_on_session_deletion() {
    let mut snapshot = snapshot();
    snapshot.sessions = (0..MAX_REMEMBERED_SESSIONS + 10)
        .map(|_| session())
        .collect();
    let mut selection = WindowSelection::new(InitialSelection::Empty);
    selection.accept_snapshot(&snapshot);
    for session in &snapshot.sessions {
        selection.select_tab(&snapshot, session.id, session.tabs[2].id);
    }
    assert_eq!(selection.remembered.len(), MAX_REMEMBERED_SESSIONS);
    snapshot.sessions.clear();
    snapshot.revision += 1;
    selection.accept_snapshot(&snapshot);
    assert!(selection.remembered.is_empty());
    assert_eq!(*selection.selected(), Selection::default());
}
