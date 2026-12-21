//! Subtabs, shared by the local and peer workspaces: the strip level and its
//! navigation, the subtab badge, the tab menu and the Tabs tree panel.
mod actions;
mod controls;
pub(crate) mod diagram;
pub(crate) mod level;
mod menu;
mod node;
mod panel;

pub(crate) use controls::{
    badge, badge_width, count_label, nav_divider, to_top_button, tree_button, tree_shortcut_hint,
    up_button,
};
pub(crate) use menu::{MenuItem, TabMenu};

use crate::{peers::source::PeerCycle, workspace::tabs::reorder::TabStrip};
use gpui::{Bounds, FocusHandle, Pixels, SharedString};
use shellfox_core::{SessionId, TabId, TabTree};
use shellfox_service::activity::AgentState;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// The workspace a subtab action acts on, checked again when it runs.
#[derive(Clone, PartialEq)]
pub(crate) enum TabSource {
    Local(TabStrip),
    Peer {
        cycle: PeerCycle,
        session: SessionId,
    },
}

pub(crate) struct Node {
    pub(crate) title: SharedString,
    pub(crate) state: AgentState,
}

/// One session's tabs as the strip and the tree panel show them.
pub(crate) struct TreeModel {
    pub(crate) source: TabSource,
    /// Viewable tabs only; hidden ones hand their subtabs to the nearest
    /// viewable ancestor.
    pub(crate) tree: TabTree,
    pub(crate) selected: Option<TabId>,
    pub(crate) nodes: HashMap<TabId, Node>,
}

impl TreeModel {
    pub(crate) fn level(&self) -> level::Level {
        level::level(&self.tree, self.selected)
    }

    /// The top-level tab the tree panel shows.
    pub(crate) fn root(&self) -> Option<TabId> {
        let selected = self.selected.filter(|&id| self.tree.contains(id));
        selected
            .map(|id| self.tree.root(id))
            .or_else(|| self.tree.children(None).first().copied())
    }

    pub(crate) fn title(&self, id: TabId) -> SharedString {
        self.nodes
            .get(&id)
            .map(|node| node.title.clone())
            .unwrap_or_default()
    }

    pub(crate) fn badge(&self, id: TabId) -> Option<level::Badge> {
        level::badge(&self.tree, id, |tab| {
            self.nodes
                .get(&tab)
                .map_or(AgentState::Shell, |node| node.state)
        })
    }
}

/// The Tabs tree panel's window state.
#[derive(Default)]
pub(crate) struct SubtabUi {
    pub(crate) open: bool,
    nodes: Rc<RefCell<HashMap<TabId, FocusHandle>>>,
    /// Where each node was painted, to place its keyboard-opened menu.
    bounds: Rc<RefCell<HashMap<TabId, Bounds<Pixels>>>>,
}

impl SubtabUi {
    fn node_focus(&self, id: TabId, cx: &gpui::App) -> FocusHandle {
        self.nodes
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_index(0))
            .clone()
    }

    fn contains_focus(&self, window: &gpui::Window) -> bool {
        self.nodes
            .borrow()
            .values()
            .any(|focus| focus.is_focused(window))
    }

    fn retain(&self, tree: &TabTree) {
        self.nodes.borrow_mut().retain(|id, _| tree.contains(*id));
        self.bounds.borrow_mut().retain(|id, _| tree.contains(*id));
    }
}

/// The question to ask before closing a tab, if any.
pub(crate) fn close_prompt(title: &str, subtabs: usize, agents: bool) -> Option<String> {
    match subtabs {
        0 if agents => Some("An agent is running in this tab. Close?".into()),
        0 => None,
        1 => Some(format!("Close {title} and its subtab?")),
        count => Some(format!("Close {title} and its {count} subtabs?")),
    }
}

#[cfg(test)]
mod tests {
    use super::close_prompt;

    #[test]
    fn closing_asks_once_for_subtabs_or_running_agents() {
        assert_eq!(close_prompt("api", 0, false), None);
        assert_eq!(
            close_prompt("api", 0, true).as_deref(),
            Some("An agent is running in this tab. Close?")
        );
        assert_eq!(
            close_prompt("api", 1, false).as_deref(),
            Some("Close api and its subtab?")
        );
        assert_eq!(
            close_prompt("api", 3, true).as_deref(),
            Some("Close api and its 3 subtabs?")
        );
    }
}
