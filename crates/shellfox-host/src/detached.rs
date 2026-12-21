//! Terminals that run without a tab. The registry keeps their generation like
//! any other, so the owner confirms their cleanup the same way; only the saved
//! tab row is missing until a session adopts them.
use crate::{
    now,
    sessions::ensure_not_prepared,
    storage::Data,
    tabs::{remove_tabs, subtab_parent},
    *,
};

/// The saved tab a detached terminal gets when a session adopts it.
#[derive(Clone, Debug)]
pub struct AdoptedTab {
    pub id: TabId,
    /// None names it like a new tab and lets the program's title replace it.
    pub title: Option<String>,
    pub cwd: String,
    pub profile_id: ProfileId,
    /// Makes it a subtab of this tab of the same session.
    pub parent_id: Option<TabId>,
}

impl Host {
    /// Registers a terminal that has no tab row. Its tab ID must be unused.
    pub fn register_detached_terminal(&self, identity: TerminalIdentity) -> Result<()> {
        let mut inner = self.lock()?;
        let data = storage::read(&inner.db)?;
        if data.tab(identity.tab_id).is_ok() || inner.registry.live.contains_key(&identity.tab_id) {
            return Err(Error::new(
                ErrorCode::Conflict,
                "This terminal ID is already in use.",
            ));
        }
        inner
            .registry
            .live
            .insert(identity.tab_id, identity.generation);
        Ok(())
    }

    /// Saves a running detached terminal as the last tab of `session`, or a
    /// subtab when it names a parent, and selects it, as adding a tab does.
    pub fn adopt_terminal(
        &self,
        session: SessionId,
        generation: Generation,
        tab: AdoptedTab,
    ) -> Result<Snapshot> {
        validation::cwd(&tab.cwd)?;
        if let Some(title) = &tab.title {
            validation::title(title)?;
        }
        self.update(ChangeReason::Sessions, move |data, registry| {
            if registry.live.get(&tab.id) != Some(&generation) {
                return Err(Error::new(
                    ErrorCode::Conflict,
                    "Terminal generation is no longer current.",
                ));
            }
            if data.tab(tab.id).is_ok() {
                return Err(Error::new(
                    ErrorCode::Conflict,
                    "This terminal already belongs to a session.",
                ));
            }
            let parents = [Some(tab.id), tab.parent_id];
            ensure_not_prepared(
                registry,
                &parents.into_iter().flatten().collect::<Vec<_>>(),
                Some(session),
            )?;
            insert(data, session, tab)?;
            Ok(true)
        })
    }

    /// Removes a running terminal's tab row and keeps its registration, so the
    /// terminal runs on without a session. Its subtabs move up to its parent.
    pub fn release_terminal(&self, identity: TerminalIdentity) -> Result<Snapshot> {
        self.update(ChangeReason::Sessions, |data, registry| {
            if registry.live.get(&identity.tab_id) != Some(&identity.generation) {
                return Err(Error::new(
                    ErrorCode::Conflict,
                    "Terminal generation is no longer current.",
                ));
            }
            let parent = data.tab(identity.tab_id)?.session_id;
            ensure_not_prepared(registry, &[identity.tab_id], Some(parent))?;
            remove_tabs(data, &[identity.tab_id])?;
            Ok(true)
        })
    }

    /// The Settings variables every new terminal gets.
    pub fn terminal_env(&self) -> Result<Vec<EnvVar>> {
        let inner = self.lock()?;
        Ok(storage::read(&inner.db)?.state.terminal_env)
    }
}

fn insert(data: &mut Data, session_id: SessionId, tab: AdoptedTab) -> Result<()> {
    let session = data.session_mut(session_id)?;
    subtab_parent(session, tab.parent_id, &tab.profile_id)?;
    let ordinal = u32::try_from(session.tabs.len())
        .map_err(|_| Error::new(ErrorCode::Validation, "Too many tabs."))?;
    let use_process_title = tab.title.is_none();
    let title = tab
        .title
        .unwrap_or_else(|| crate::tabs::default_title(ordinal));
    let created_at = now();
    session.tabs.push(Tab {
        id: tab.id,
        session_id,
        title,
        use_process_title,
        cwd: tab.cwd,
        ordinal,
        parent_id: tab.parent_id,
        created_at: created_at.clone(),
        wsl_launch: WslLaunchBinding::for_new_tab(&tab.profile_id),
        profile_id: tab.profile_id,
    });
    session.updated_at = created_at;
    data.select(session_id, Some(tab.id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> (tempfile::TempDir, Host, SessionId) {
        // Host::open fails in the macOS system temp folder; keep data under tmp/.
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tmp");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let host = Host::open(dir.path()).unwrap();
        let snapshot = host
            .create_session(CreateSession {
                request_id: SessionId::new(),
                title: None,
                cwd: dir.path().to_string_lossy().into_owned(),
                profile_id: ProfileId::new("cmd").unwrap(),
            })
            .unwrap();
        let session = snapshot.sessions[0].id;
        (dir, host, session)
    }
    fn adopted(dir: &tempfile::TempDir, id: TabId) -> AdoptedTab {
        AdoptedTab {
            id,
            title: None,
            cwd: dir.path().to_string_lossy().into_owned(),
            profile_id: ProfileId::new("cmd").unwrap(),
            parent_id: None,
        }
    }

    #[test]
    fn a_detached_terminal_joins_a_session_leaves_it_and_stops() {
        let (dir, host, session) = host();
        let identity = TerminalIdentity {
            tab_id: TabId::new(),
            generation: Generation::new(),
        };
        host.register_detached_terminal(identity).unwrap();
        assert!(host.register_detached_terminal(identity).is_err());
        let snapshot = host
            .adopt_terminal(session, identity.generation, adopted(&dir, identity.tab_id))
            .unwrap();
        let tabs = &snapshot.sessions[0].tabs;
        assert_eq!(tabs.last().unwrap().id, identity.tab_id);
        assert_eq!(tabs.last().unwrap().ordinal as usize, tabs.len() - 1);
        assert_eq!(snapshot.selection.tab_id, Some(identity.tab_id));
        // A second adoption, or one naming another generation, is refused.
        assert!(host
            .adopt_terminal(session, identity.generation, adopted(&dir, identity.tab_id))
            .is_err());
        let snapshot = host.release_terminal(identity).unwrap();
        assert!(snapshot.sessions[0]
            .tabs
            .iter()
            .all(|tab| tab.id != identity.tab_id));
        host.terminal_stopped(identity).unwrap();
        assert!(host
            .adopt_terminal(session, identity.generation, adopted(&dir, identity.tab_id))
            .is_err());
    }

    #[test]
    fn an_unregistered_or_saved_tab_cannot_be_adopted() {
        let (dir, host, session) = host();
        let generation = Generation::new();
        assert!(host
            .adopt_terminal(session, generation, adopted(&dir, TabId::new()))
            .is_err());
        let saved = host.snapshot().unwrap().sessions[0].tabs[0].id;
        assert!(host
            .register_detached_terminal(TerminalIdentity {
                tab_id: saved,
                generation,
            })
            .is_err());
    }
}
