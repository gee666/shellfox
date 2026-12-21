//! The selected local session as a tree: the strip's level, the tree panel's
//! model, local tab creation, and what the tab menu can do with a local tab.
use super::reorder::TabStrip;
use crate::{
    root::Root,
    subtabs::{MenuItem, Node, TabSource, TreeModel, level},
    workspace::AfterAction,
};
use gpui::{Context, Window};
use shellfox_core::{AddTab, MAX_TAB_DEPTH, ProfileId, Session, SessionId, TabId, TabTree};
use shellfox_host::HostRequest;
use shellfox_service::native::NativeAction;
use std::collections::HashSet;

impl Root {
    pub(crate) fn local_session(&self, id: SessionId) -> Option<&Session> {
        self.snapshot
            .as_ref()?
            .sessions
            .iter()
            .find(|session| session.id == id)
    }

    /// The session's viewable tabs as a tree. A shell that exited before the
    /// host removed its row already hands its subtabs to its parent.
    pub(crate) fn local_tree(&self, session: &Session) -> TabTree {
        let viewable: HashSet<TabId> = session
            .tabs
            .iter()
            .filter(|tab| self.local_tab_viewable(tab))
            .map(|tab| tab.id)
            .collect();
        session.tab_tree().visible(|id| viewable.contains(&id))
    }

    /// The tabs the strip shows for `session`.
    pub(crate) fn local_level_of(&self, session: SessionId) -> Vec<TabId> {
        let Some(session) = self.local_session(session) else {
            return Vec::new();
        };
        let selected = self
            .selected_tab()
            .filter(|_| self.selected_session() == Some(session.id));
        level::level(&self.local_tree(session), selected).tabs
    }

    pub(crate) fn local_tree_model(&self, cx: &Context<Self>) -> Option<TreeModel> {
        let strip = self.local_strip(cx)?;
        let session = self.local_session(strip.session())?;
        let tree = self.local_tree(session);
        let nodes = session
            .tabs
            .iter()
            .filter(|tab| tree.contains(tab.id))
            .map(|tab| {
                let node = Node {
                    title: self.display_tab_title(tab).to_owned().into(),
                    state: self.tab_agent_state(tab, cx),
                };
                (tab.id, node)
            })
            .collect();
        Some(TreeModel {
            source: TabSource::Local(strip),
            tree,
            selected: self.selected_tab(),
            nodes,
        })
    }

    /// Whether `session` takes new tabs now. Automation views stay alone.
    pub(crate) fn local_accepts_tabs(&self, session: &Session) -> bool {
        self.host.is_some()
            && !self.dialogs.user_action_pending
            && !session
                .tabs
                .iter()
                .any(|tab| tab.profile_id.is_automation())
    }

    /// Whether `session` takes a new tab now and a profile can run it.
    pub(crate) fn local_can_add(&self, session: &Session) -> bool {
        self.local_accepts_tabs(session)
            && self
                .workspace
                .profiles
                .iter()
                .any(|profile| profile.available)
    }

    pub(crate) fn local_tab_action_enabled(
        &self,
        strip: TabStrip,
        id: TabId,
        item: MenuItem,
    ) -> bool {
        match item {
            MenuItem::Rename => true,
            MenuItem::NewSubtab => self.local_session(strip.session()).is_some_and(|session| {
                self.local_can_add(session) && session.tab_tree().depth(id) + 1 < MAX_TAB_DEPTH
            }),
            MenuItem::MoveLeft => self.can_move_local_tab(strip, id, -1),
            MenuItem::MoveRight => self.can_move_local_tab(strip, id, 1),
            MenuItem::Close => self.tab_close_identity(id).is_some(),
        }
    }

    pub(crate) fn run_local_tab_action(
        &mut self,
        strip: TabStrip,
        id: TabId,
        item: MenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match item {
            MenuItem::Rename => {
                // The title is edited in place, so its tab must be on the strip.
                self.select_tab(id, window, cx);
                self.rename_tab_dialog(id, window, cx);
            }
            MenuItem::NewSubtab => self.add_tab(strip.session(), Some(id), window, cx),
            MenuItem::MoveLeft => self.move_local_tab(strip, id, -1, window, cx),
            MenuItem::MoveRight => self.move_local_tab(strip, id, 1, window, cx),
            MenuItem::Close => {
                if let Some(target) = self.tab_close_identity(id) {
                    self.request_tab_close(target, window, cx);
                }
            }
        }
    }

    /// Adds a tab to the session, as a subtab of `parent` when given. A subtab
    /// picks its profile from its parent's folder.
    pub(crate) fn add_tab(
        &mut self,
        id: SessionId,
        parent: Option<TabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.local_session(id);
        let cwd = session.and_then(|session| match parent {
            Some(parent) => session
                .tabs
                .iter()
                .find(|tab| tab.id == parent)
                .map(|tab| &tab.cwd),
            None => Some(&session.cwd),
        });
        let profile = cwd
            .and_then(|cwd| self.profile_for_directory(cwd))
            .and_then(|profile| ProfileId::new(profile).ok());
        let Some(profile_id) = profile else {
            self.notifications
                .error("No discovered interactive terminal profile is available.".into());
            cx.notify();
            return;
        };
        self.submit_native(
            NativeAction::Metadata(HostRequest::AddTab {
                session_id: id,
                input: AddTab {
                    title: None,
                    cwd: None,
                    profile_id,
                    parent_id: parent,
                },
            }),
            AfterAction::NewTab,
            window,
            cx,
        );
    }
}
