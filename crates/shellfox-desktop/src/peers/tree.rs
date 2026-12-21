//! The selected peer session as a tree, and what the tab menu can do with a
//! peer tab. A host that predates subtabs shows a flat strip and no subtab UI.
use super::*;
use crate::subtabs::{self, MenuItem, Node, TabSource, TreeModel};
use session_dialog::Editor;
use shellfox_core::MAX_TAB_DEPTH;
use shellfox_protocol::{SessionDto, TabDto, TabLifecycle};
use sidebar_actions::Mutation;

impl Root {
    pub(crate) fn peer_source_current(
        &self,
        cycle: &source::PeerCycle,
        session: SessionId,
    ) -> bool {
        !self.close.closing
            && !self.peer_ui.frozen
            && self.peers.current(cycle)
            && self.peers.selected_peer().is_some_and(|(peer, state)| {
                *peer == cycle.peer
                    && state.phase == source::Phase::Connected
                    && state.selected_session == Some(session)
            })
    }

    /// The selected peer session's strip model, flat for a host without subtabs.
    pub(super) fn peer_strip_model(&self) -> Option<TreeModel> {
        let (peer, state) = self.peers.selected_peer()?;
        let session = self.selected_peer_session()?;
        let tree = catalog::tree(session, state.parents.as_ref());
        let nodes = session
            .tabs
            .iter()
            .filter(|tab| tree.contains(tab.id))
            .map(|tab| {
                let busy = self.peer_tab_busy(peer, tab.id).unwrap_or(false);
                let node = Node {
                    title: tab.title.clone().into(),
                    state: catalog::tab_state(tab, busy),
                };
                (tab.id, node)
            })
            .collect();
        Some(TreeModel {
            source: TabSource::Peer {
                cycle: source::PeerCycle {
                    peer: peer.clone(),
                    generation: state.cycle,
                },
                session: session.id,
            },
            selected: state.selected_tab.filter(|id| tree.contains(*id)),
            tree,
            nodes,
        })
    }

    /// Whether the selected peer's host has subtabs. Cheap enough for every render.
    pub(super) fn peer_subtabs_supported(&self) -> bool {
        self.peers
            .selected_peer()
            .is_some_and(|(_, state)| state.parents.is_some())
    }

    /// The tree for subtab controls; None when the host predates subtabs.
    pub(crate) fn peer_tree_model(&self) -> Option<TreeModel> {
        if self.peer_subtabs_supported() {
            self.peer_strip_model()
        } else {
            None
        }
    }

    fn selected_peer_session(&self) -> Option<&SessionDto> {
        let (_, state) = self.peers.selected_peer()?;
        if state.phase != source::Phase::Connected {
            return None;
        }
        state
            .snapshot
            .as_ref()?
            .sessions
            .iter()
            .find(|session| Some(session.id) == state.selected_session)
    }

    fn peer_tab(
        &self,
        cycle: &source::PeerCycle,
        session: SessionId,
        id: TabId,
    ) -> Option<&TabDto> {
        self.peer_session(cycle, session)?
            .tabs
            .iter()
            .find(|tab| tab.id == id)
    }

    pub(crate) fn peer_tab_action_enabled(
        &self,
        cycle: &source::PeerCycle,
        session: SessionId,
        id: TabId,
        item: MenuItem,
    ) -> bool {
        let Some(tab) = self.peer_tab(cycle, session, id) else {
            return false;
        };
        if self.peer_ui.pending.contains(&cycle.peer) {
            return false;
        }
        match item {
            MenuItem::Rename => true,
            MenuItem::NewSubtab => {
                let parents = self
                    .peers
                    .peers
                    .get(&cycle.peer)
                    .and_then(|state| state.parents.as_ref());
                let session = self.peer_session(cycle, session);
                parents.zip(session).is_some_and(|(parents, session)| {
                    session.can_add_tab
                        && catalog::tree(session, Some(parents)).depth(id) + 1 < MAX_TAB_DEPTH
                })
            }
            MenuItem::Close => {
                tab.generation.is_some() && !matches!(tab.lifecycle, TabLifecycle::Closed)
            }
            MenuItem::MoveLeft | MenuItem::MoveRight => false,
        }
    }

    pub(crate) fn run_peer_tab_action(
        &mut self,
        cycle: source::PeerCycle,
        session: SessionId,
        id: TabId,
        item: MenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match item {
            MenuItem::NewSubtab => self.add_peer_tab(Some(id), window, cx),
            MenuItem::Rename => {
                // The title is edited in place, so its tab must be on the strip.
                self.select_peer_session(cycle.clone(), session, Some(id), window, cx);
                self.open_peer_tab_dialog(cycle, session, id, false, window, cx);
            }
            MenuItem::Close => self.request_peer_tab_close(cycle, session, id, window, cx),
            MenuItem::MoveLeft | MenuItem::MoveRight => {}
        }
    }

    fn request_peer_tab_close(
        &mut self,
        cycle: source::PeerCycle,
        session: SessionId,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.peer_close_prompt(&cycle, session, id).is_some() {
            self.open_peer_tab_dialog(cycle, session, id, true, window, cx);
        } else if let Some(generation) = self
            .peer_tab(&cycle, session, id)
            .and_then(|tab| tab.generation)
        {
            self.mutate_peer_session(
                cycle,
                session,
                Mutation::CloseTab(id, generation),
                window,
                cx,
            );
        }
    }

    /// The question to ask before closing a peer tab and its subtabs, if any.
    pub(super) fn peer_close_prompt(
        &self,
        cycle: &source::PeerCycle,
        session: SessionId,
        id: TabId,
    ) -> Option<String> {
        let tabs = &self.peer_session(cycle, session)?.tabs;
        let closing = self
            .peer_strip_model()
            .map(|model| model.tree.subtree(id))
            .filter(|subtree| !subtree.is_empty())
            .unwrap_or_else(|| vec![id]);
        let agents = tabs.iter().any(|tab| {
            closing.contains(&tab.id)
                && tab.agents > 0
                && !matches!(tab.lifecycle, TabLifecycle::Closed)
        });
        let title = tabs
            .iter()
            .find(|tab| tab.id == id)
            .map_or("", |tab| tab.title.as_str());
        subtabs::close_prompt(title, closing.len() - 1, agents)
    }

    /// The inline confirmation for closing a peer tab, while it is asked.
    pub(super) fn peer_close_confirmation(
        &self,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Some(Dialog::PeerSession(dialog)) = &self.dialogs.current else {
            return None;
        };
        let Editor::CloseTab(id) = dialog.editor else {
            return None;
        };
        let tab = self.peer_tab(&dialog.cycle, dialog.id, id)?;
        let title = format!("Close terminal {}?", tab.title);
        let prompt = self
            .peer_close_prompt(&dialog.cycle, dialog.id, id)
            .unwrap_or_else(|| title.clone());
        Some(self.close_confirmation(title, prompt, palette, cx))
    }
}
