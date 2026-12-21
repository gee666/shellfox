//! A peer's catalog: its snapshot and subtab links, read in one refresh so the
//! strip never shows one without the other.
use crate::host_client::peer_v1::V1Binding;
use shellfox_core::TabTree;
use shellfox_protocol::{ManagerSnapshot, SessionDto, TabDto, TabId, TabStatus};
use shellfox_service::activity::AgentState;
use std::collections::HashMap;

pub(crate) type Parents = HashMap<TabId, TabId>;

pub(crate) struct PeerCatalog {
    pub snapshot: ManagerSnapshot,
    pub links: Links,
}

/// The outcome of reading subtab links beside a snapshot.
pub(crate) enum Links {
    /// Each subtab's parent.
    Read(Parents),
    /// The host predates subtabs.
    Unsupported,
    /// The read failed. The previous links of the same connection stay.
    Failed,
}

impl Links {
    /// The links to keep, given those of the last read on this connection.
    pub(crate) fn merge(self, previous: Option<Parents>) -> Option<Parents> {
        match self {
            Self::Read(parents) => Some(parents),
            Self::Unsupported => None,
            Self::Failed => previous,
        }
    }
}

#[cfg(test)]
impl From<ManagerSnapshot> for PeerCatalog {
    fn from(snapshot: ManagerSnapshot) -> Self {
        Self {
            snapshot,
            links: Links::Unsupported,
        }
    }
}

pub(crate) async fn read(binding: &V1Binding) -> anyhow::Result<PeerCatalog> {
    let snapshot = binding.v1_snapshot().await?;
    // A failed link read never fails the refresh.
    let links = match binding.v1_tab_parents().await {
        Ok(Some(links)) => Links::Read(
            links
                .into_iter()
                .map(|link| (link.tab_id, link.parent_id))
                .collect(),
        ),
        Ok(None) => Links::Unsupported,
        Err(_) => Links::Failed,
    };
    Ok(PeerCatalog { snapshot, links })
}

/// The session's viewable tabs as a tree. Without links every tab is top-level.
pub(crate) fn tree(session: &SessionDto, parents: Option<&Parents>) -> TabTree {
    let all = TabTree::new(session.tabs.iter().map(|tab| {
        let parent = parents.and_then(|parents| parents.get(&tab.id).copied());
        (tab.id, parent)
    }));
    all.visible(|id| {
        session
            .tabs
            .iter()
            .any(|tab| tab.id == id && super::source::viewable_tab(tab))
    })
}

/// A peer tab's status dot. `busy` reports an agent working right now.
pub(crate) fn tab_state(tab: &TabDto, busy: bool) -> AgentState {
    match tab.status {
        TabStatus::Error => AgentState::Error,
        TabStatus::Running if busy => AgentState::Busy,
        TabStatus::Running => AgentState::Running,
        TabStatus::Waiting | TabStatus::Unknown => AgentState::Shell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shellfox_protocol::TabLifecycle;

    fn session(count: usize) -> SessionDto {
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../shellfox-client/tests/fixtures/manager-snapshot-success.json"
        ))
        .unwrap();
        let snapshot: ManagerSnapshot = serde_json::from_value(raw["value"].clone()).unwrap();
        let mut session = snapshot.sessions[0].clone();
        let tab = session.tabs[0].clone();
        session.tabs = (0..count)
            .map(|_| TabDto {
                id: TabId::new(),
                lifecycle: TabLifecycle::Open,
                terminal_kind: None,
                ..tab.clone()
            })
            .collect();
        session
    }

    #[test]
    fn links_build_the_tree_and_a_closed_parent_hands_down_its_subtabs() {
        let mut session = session(3);
        let ids: Vec<_> = session.tabs.iter().map(|tab| tab.id).collect();
        let parents = HashMap::from([(ids[1], ids[0]), (ids[2], ids[1])]);
        assert!(tree(&session, None).children(None).len() == 3);
        let linked = tree(&session, Some(&parents));
        assert_eq!(linked.children(None), &[ids[0]]);
        assert_eq!(linked.depth(ids[2]), 2);
        session.tabs[1].lifecycle = TabLifecycle::Closed;
        session.tabs[1].profile_id = Some(Some("pwsh".into()));
        let promoted = tree(&session, Some(&parents));
        assert!(!promoted.contains(ids[1]));
        assert_eq!(promoted.children(Some(ids[0])), &[ids[2]]);
    }

    /// A connected peer whose catalog holds one session with `count` tabs.
    fn connected(
        count: usize,
    ) -> (
        super::super::source::PeerSources,
        super::super::source::PeerCycle,
        ManagerSnapshot,
    ) {
        use super::super::source::{PeerSources, Phase};
        let id = shellfox_protocol::AuthenticatedPeerId::new("n-subtabs").unwrap();
        let mut sources = PeerSources::default();
        sources.inventory(&[shellfox_service::remote::native::RemotePeer {
            id: id.as_str().into(),
            hostname: "subtabs".into(),
            addresses: vec![],
            online: true,
            remembered: true,
            host_confirmed: true,
            connection: shellfox_service::remote::native::RemoteConnection::Disconnected,
            last_error: None,
            attempt_id: None,
        }]);
        let cycle = sources.begin(&id).unwrap();
        sources.phase(&cycle, Phase::Connected, None);
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../shellfox-client/tests/fixtures/manager-snapshot-success.json"
        ))
        .unwrap();
        let mut snapshot: ManagerSnapshot = serde_json::from_value(raw["value"].clone()).unwrap();
        snapshot.sessions = vec![session(count)];
        (sources, cycle, snapshot)
    }

    fn read(snapshot: &ManagerSnapshot, parents: &Parents, revision: u64) -> PeerCatalog {
        let mut snapshot = snapshot.clone();
        snapshot.revision = revision;
        PeerCatalog {
            snapshot,
            links: Links::Read(parents.clone()),
        }
    }

    #[test]
    fn a_vanished_peer_subtab_hands_the_view_to_its_sibling_then_its_parent() {
        let (mut sources, cycle, mut snapshot) = connected(3);
        let session_id = snapshot.sessions[0].id;
        let ids: Vec<_> = snapshot.sessions[0].tabs.iter().map(|tab| tab.id).collect();
        // ids[0] ─┬ ids[1]
        //         └ ids[2]
        let parents = HashMap::from([(ids[1], ids[0]), (ids[2], ids[0])]);
        assert!(sources.catalog(&cycle, read(&snapshot, &parents, 1)));
        sources.select(&cycle, session_id, Some(ids[2])).unwrap();
        snapshot.sessions[0].tabs.remove(2);
        assert!(sources.catalog(&cycle, read(&snapshot, &parents, 2)));
        assert_eq!(sources.peers[&cycle.peer].selected_tab, Some(ids[1]));
        snapshot.sessions[0].tabs.remove(1);
        assert!(sources.catalog(&cycle, read(&snapshot, &parents, 3)));
        assert_eq!(sources.peers[&cycle.peer].selected_tab, Some(ids[0]));
    }

    #[test]
    fn a_closed_peer_parent_hands_the_view_to_its_sibling_and_levels_recall_their_subtab() {
        let (mut sources, cycle, mut snapshot) = connected(4);
        let session_id = snapshot.sessions[0].id;
        let ids: Vec<_> = snapshot.sessions[0].tabs.iter().map(|tab| tab.id).collect();
        // ids[0] ─┬ ids[1] ─ ids[3]
        //         └ ids[2]
        let parents = HashMap::from([(ids[1], ids[0]), (ids[2], ids[0]), (ids[3], ids[1])]);
        assert!(sources.catalog(&cycle, read(&snapshot, &parents, 1)));
        sources.select(&cycle, session_id, Some(ids[2])).unwrap();
        sources.select(&cycle, session_id, Some(ids[3])).unwrap();
        let state = &sources.peers[&cycle.peer];
        assert_eq!(state.recent_child(ids[0]), Some(ids[2]));
        assert_eq!(state.recent_child(ids[1]), Some(ids[3]));
        snapshot.sessions[0]
            .tabs
            .retain(|tab| tab.id != ids[1] && tab.id != ids[3]);
        assert!(sources.catalog(&cycle, read(&snapshot, &parents, 2)));
        let state = &sources.peers[&cycle.peer];
        assert_eq!(state.selected_tab, Some(ids[2]));
        assert_eq!(state.recent_child(ids[1]), None);
    }

    #[test]
    fn a_peer_keeps_its_links_through_a_failed_read_on_the_same_connection_only() {
        let links = HashMap::from([(TabId::new(), TabId::new())]);
        let read = Links::Read(links.clone());
        assert_eq!(read.merge(None), Some(links.clone()));
        assert_eq!(
            Links::Failed.merge(Some(links.clone())),
            Some(links.clone())
        );
        assert_eq!(Links::Failed.merge(None), None);
        assert_eq!(Links::Unsupported.merge(Some(links)), None);
    }

    #[test]
    fn peer_status_maps_to_the_same_dots_as_local_tabs() {
        let mut tab = session(1).tabs[0].clone();
        for (status, busy, state) in [
            (TabStatus::Error, true, AgentState::Error),
            (TabStatus::Running, true, AgentState::Busy),
            (TabStatus::Running, false, AgentState::Running),
            (TabStatus::Waiting, true, AgentState::Shell),
            (TabStatus::Unknown, false, AgentState::Shell),
        ] {
            tab.status = status;
            assert_eq!(tab_state(&tab, busy), state);
        }
    }
}
