//! Subtab actions, dispatched to the workspace they belong to.
use super::{MenuItem, TabSource, TreeModel, level};
use crate::root::Root;
use gpui::{Context, Window};
use shellfox_core::TabId;

impl Root {
    /// The tabs of the workspace in view, as a tree. None for a peer that
    /// predates subtabs, so no subtab control shows there.
    pub(crate) fn current_tree_model(&self, cx: &Context<Self>) -> Option<TreeModel> {
        if self.is_local_source() {
            self.local_tree_model(cx)
        } else {
            self.peer_tree_model()
        }
    }

    /// Whether an action recorded for `source` may still run.
    pub(crate) fn tab_source_current(&self, source: &TabSource, cx: &Context<Self>) -> bool {
        match source {
            TabSource::Local(strip) => self.tab_reorder_scope(cx) == Some(*strip),
            TabSource::Peer { cycle, session } => self.peer_source_current(cycle, *session),
        }
    }

    pub(crate) fn tab_action_enabled(&self, source: &TabSource, id: TabId, item: MenuItem) -> bool {
        match source {
            TabSource::Local(strip) => self.local_tab_action_enabled(*strip, id, item),
            TabSource::Peer { cycle, session } => {
                self.peer_tab_action_enabled(cycle, *session, id, item)
            }
        }
    }

    pub(crate) fn run_tab_action(
        &mut self,
        source: TabSource,
        id: TabId,
        item: MenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tab_source_current(&source, cx) || !self.tab_action_enabled(&source, id, item) {
            return;
        }
        match source {
            TabSource::Local(strip) => self.run_local_tab_action(strip, id, item, window, cx),
            TabSource::Peer { cycle, session } => {
                self.run_peer_tab_action(cycle, session, id, item, window, cx)
            }
        }
    }

    pub(crate) fn select_source_tab(
        &mut self,
        source: &TabSource,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match source {
            TabSource::Local(strip) => {
                if self.selected_session() == Some(strip.session()) {
                    self.select_tab(id, window, cx);
                }
            }
            TabSource::Peer { cycle, session } => {
                if self.peer_source_current(cycle, *session) {
                    self.select_peer_session(cycle.clone(), *session, Some(id), window, cx);
                }
            }
        }
    }

    /// Shows `id`'s subtabs, starting with the one used last.
    pub(crate) fn enter_subtabs(
        &mut self,
        source: &TabSource,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(model) = self.current_tree_model(cx) else {
            return;
        };
        let target = level::enter(&model.tree, id, |children| match source {
            TabSource::Local(strip) => self
                .workspace
                .navigation
                .recent_tab(strip.session(), children),
            TabSource::Peer { cycle, .. } => self
                .peers
                .peers
                .get(&cycle.peer)
                .and_then(|state| state.recent_child(id)),
        });
        if let Some(target) = target {
            self.select_source_tab(source, target, window, cx);
        }
    }

    /// Files and the tree panel share the right side; Files wins.
    pub(crate) fn subtab_panel_shown(&self) -> bool {
        self.subtabs.open && !self.files_shown_here()
    }

    pub(crate) fn files_shown_here(&self) -> bool {
        self.files.panel.as_ref().is_some_and(|files| {
            files.visible && (self.is_local_source() || files.source == self.peers.selected)
        })
    }

    pub(crate) fn toggle_subtab_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subtab_panel_shown() {
            let restore = self.subtabs.contains_focus(window);
            self.subtabs.open = false;
            if restore {
                self.focus_selected(window, cx);
            }
        } else if let Some(model) = self.current_tree_model(cx) {
            if self.files_shown_here() {
                self.toggle_files_layout(window, cx);
            }
            self.subtabs.open = true;
            if let Some(id) = model.selected.or_else(|| model.root()) {
                self.subtabs.node_focus(id, cx).focus(window);
            }
        }
        cx.notify();
    }
}
