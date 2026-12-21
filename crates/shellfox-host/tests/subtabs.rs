use shellfox_host::*;

struct Fixture {
    _directory: tempfile::TempDir,
    host: Host,
    session: SessionId,
    root: TabId,
}

fn fixture() -> Fixture {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp");
    std::fs::create_dir_all(&scratch).unwrap();
    let directory = tempfile::tempdir_in(scratch).unwrap();
    let host = Host::open(directory.path()).unwrap();
    let created = host
        .create_session(CreateSession {
            request_id: SessionId::new(),
            title: None,
            cwd: "/work".into(),
            profile_id: ProfileId::default(),
        })
        .unwrap();
    let session = created.sessions[0].id;
    let root = created.sessions[0].tabs[0].id;
    Fixture {
        _directory: directory,
        host,
        session,
        root,
    }
}

fn input(parent: Option<TabId>) -> AddTab {
    AddTab {
        title: None,
        cwd: None,
        profile_id: ProfileId::default(),
        parent_id: parent,
    }
}

impl Fixture {
    /// Adds a tab and returns its ID.
    fn add(&self, parent: Option<TabId>) -> TabId {
        let snapshot = self.host.add_tab(self.session, input(parent)).unwrap();
        snapshot.selection.tab_id.unwrap()
    }
    fn tabs(&self) -> Vec<Tab> {
        self.host.snapshot().unwrap().sessions[0].tabs.clone()
    }
    fn parent(&self, id: TabId) -> Option<TabId> {
        self.tabs()
            .iter()
            .find(|tab| tab.id == id)
            .unwrap()
            .parent_id
    }
    fn selected(&self) -> Option<TabId> {
        self.host.snapshot().unwrap().selection.tab_id
    }
    fn live(&self, tab: TabId) -> TerminalIdentity {
        let identity = TerminalIdentity {
            tab_id: tab,
            generation: Generation::new(),
        };
        self.host.register_terminal(identity).unwrap();
        identity
    }
}

#[test]
fn a_subtab_joins_its_parent_and_inherits_its_folder() {
    let f = fixture();
    f.host
        .add_tab(
            f.session,
            AddTab {
                cwd: Some("/work/sub".into()),
                ..input(Some(f.root))
            },
        )
        .unwrap();
    let child = f.selected().unwrap();
    let grandchild = f.add(Some(child));
    let tabs = f.tabs();
    assert_eq!(
        tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(),
        [f.root, child, grandchild]
    );
    assert_eq!(f.parent(child), Some(f.root));
    assert_eq!(tabs[2].parent_id, Some(child));
    assert_eq!(tabs[2].cwd, "/work/sub");
}

#[test]
fn a_parent_must_be_a_shell_tab_of_the_same_session_within_the_depth_limit() {
    let f = fixture();
    let other = f
        .host
        .create_session(CreateSession {
            request_id: SessionId::new(),
            title: None,
            cwd: "/elsewhere".into(),
            profile_id: ProfileId::default(),
        })
        .unwrap()
        .selection
        .session_id
        .unwrap();
    let refused = f.host.add_tab(other, input(Some(f.root))).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Validation);
    assert!(f
        .host
        .add_tab(f.session, input(Some(TabId::new())))
        .is_err());

    let automation = ProfileId::new(AUTOMATION_PROFILE_ID).unwrap();
    let replay = AddTab {
        profile_id: automation.clone(),
        ..input(Some(f.root))
    };
    assert!(f.host.add_tab(f.session, replay).is_err());
    let replay = f
        .host
        .add_tab(
            f.session,
            AddTab {
                profile_id: automation,
                ..input(None)
            },
        )
        .unwrap()
        .selection
        .tab_id;
    assert!(f.host.add_tab(f.session, input(replay)).is_err());

    let mut deepest = f.root;
    for _ in 1..MAX_TAB_DEPTH {
        deepest = f.add(Some(deepest));
    }
    let refused = f.host.add_tab(f.session, input(Some(deepest))).unwrap_err();
    assert_eq!(refused.message, "Subtabs cannot nest any deeper.");
}

#[test]
fn closing_a_tab_prepares_and_commits_its_whole_subtree() {
    let f = fixture();
    let sibling = f.add(None);
    let child = f.add(Some(f.root));
    let grandchild = f.add(Some(child));
    let root = f.live(f.root);
    let deep = f.live(grandchild);

    let prepared = f.host.prepare_close_terminal(root).unwrap();
    assert_eq!(prepared.tabs, [f.root, child, grandchild]);
    assert_eq!(prepared.terminals, [root, deep]);
    // Nothing inside a prepared subtree may change or close separately.
    assert!(f.host.add_tab(f.session, input(Some(grandchild))).is_err());
    assert!(f.host.prepare_close_tab(child).is_err());
    assert!(f
        .host
        .register_terminal(TerminalIdentity {
            tab_id: child,
            generation: Generation::new()
        })
        .is_err());
    assert_eq!(
        f.host.commit_close(prepared.token).unwrap_err().code,
        ErrorCode::CleanupRequired
    );

    f.host.terminal_stopped(root).unwrap();
    f.host.terminal_stopped(deep).unwrap();
    let closed = f.host.commit_close(prepared.token).unwrap();
    let left: Vec<_> = closed.sessions[0].tabs.iter().map(|tab| tab.id).collect();
    assert_eq!(left, [sibling]);
    assert_eq!(closed.selection.tab_id, Some(sibling));
}

#[test]
fn a_terminal_close_checks_the_generation_of_the_subtree_top_only() {
    let f = fixture();
    let child = f.add(Some(f.root));
    f.live(child);
    let stale = TerminalIdentity {
        tab_id: f.root,
        generation: Generation::new(),
    };
    assert_eq!(
        f.host.prepare_close_terminal(stale).unwrap_err().code,
        ErrorCode::Conflict
    );
    let root = f.live(f.root);
    let prepared = f.host.prepare_close_terminal(root).unwrap();
    assert_eq!(prepared.terminals.len(), 2);
}

#[test]
fn an_exited_row_goes_alone_and_its_subtabs_move_up() {
    let f = fixture();
    let middle = f.add(Some(f.root));
    let first = f.add(Some(middle));
    let second = f.add(Some(middle));
    let after = f.add(Some(f.root));
    let exited = f.live(middle);
    f.host.select_tab(middle).unwrap();

    let prepared = f.host.prepare_close_exited(exited).unwrap();
    assert_eq!(prepared.tabs, [middle]);
    f.host.terminal_stopped(exited).unwrap();
    let closed = f.host.commit_close(prepared.token).unwrap();
    let tabs = &closed.sessions[0].tabs;
    assert_eq!(
        tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(),
        [f.root, first, second, after]
    );
    assert!(tabs[1..].iter().all(|tab| tab.parent_id == Some(f.root)));
    // The old tree had no earlier sibling, so the next one takes over.
    assert_eq!(closed.selection.tab_id, Some(after));
}

#[test]
fn releasing_a_terminal_promotes_its_subtabs() {
    let f = fixture();
    let middle = f.add(Some(f.root));
    let child = f.add(Some(middle));
    let identity = f.live(middle);
    f.host.select_tab(middle).unwrap();
    let snapshot = f.host.release_terminal(identity).unwrap();
    let tabs = &snapshot.sessions[0].tabs;
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[1].id, child);
    assert_eq!(tabs[1].parent_id, Some(f.root));
    assert_eq!(snapshot.selection.tab_id, Some(f.root));
}

#[test]
fn an_adopted_terminal_may_join_as_a_subtab() {
    let f = fixture();
    let identity = TerminalIdentity {
        tab_id: TabId::new(),
        generation: Generation::new(),
    };
    f.host.register_detached_terminal(identity).unwrap();
    let adopted = |parent| AdoptedTab {
        id: identity.tab_id,
        title: None,
        cwd: "/work".into(),
        profile_id: ProfileId::default(),
        parent_id: parent,
    };
    assert!(f
        .host
        .adopt_terminal(f.session, identity.generation, adopted(Some(TabId::new())))
        .is_err());
    f.host
        .adopt_terminal(f.session, identity.generation, adopted(Some(f.root)))
        .unwrap();
    assert_eq!(f.parent(identity.tab_id), Some(f.root));
}

#[test]
fn selection_falls_back_to_the_first_top_level_tab() {
    let f = fixture();
    let child = f.add(Some(f.root));
    // A subtab may come first in flat order; the default is still a root.
    f.host.reorder_tabs(f.session, &[child, f.root]).unwrap();
    let other = f
        .host
        .create_session(CreateSession {
            request_id: SessionId::new(),
            title: None,
            cwd: "/other".into(),
            profile_id: ProfileId::default(),
        })
        .unwrap();
    assert_ne!(other.selection.session_id, Some(f.session));
    let back = f.host.select_session(f.session).unwrap();
    assert_eq!(back.selection.tab_id, Some(f.root));

    // A closed selected root with no earlier sibling hands over to the next.
    let second = f.add(None);
    f.host.select_tab(f.root).unwrap();
    let closed = f.host.close_tab(f.root).unwrap();
    assert_eq!(closed.selection.tab_id, Some(second));
}

#[test]
fn closing_without_live_terminals_removes_the_subtree() {
    let f = fixture();
    let child = f.add(Some(f.root));
    f.add(Some(child));
    let sibling = f.add(None);
    let closed = f.host.close_tab(child).unwrap();
    let left: Vec<_> = closed.sessions[0].tabs.iter().map(|tab| tab.id).collect();
    assert_eq!(left, [f.root, sibling]);
}
