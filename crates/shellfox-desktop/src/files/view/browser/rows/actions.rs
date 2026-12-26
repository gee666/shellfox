use crate::{
    accessibility::{
        Action, Role, SemanticAction, SemanticActionKind, SemanticFrame, SemanticNode,
    },
    files::tree::Branch,
    root::Root,
};
use gpui::{AnyElement, Context, FocusHandle, Window, prelude::*};
use shellfox_files::EntryKind;
pub(super) fn enter_key(path: &str) -> String {
    format!("files/tree-enter/{path}")
}
pub(super) fn row_key(path: &str) -> String {
    format!("files/tree-entry/{path}")
}
pub(super) fn retry_key(path: &str) -> String {
    format!("files/tree-retry/{path}")
}

pub(super) fn row_semantics<E: IntoElement>(
    frame: &SemanticFrame,
    key: &str,
    label: String,
    enabled: bool,
    selected: bool,
    focus: Option<FocusHandle>,
    element: E,
) -> AnyElement {
    match (frame.id_for(key), frame.id_for("root/files")) {
        (Ok(id), Ok(parent)) => {
            let mut node = SemanticNode::new(id, Some(parent), Role::Button, label);
            node.data.set_selected(selected);
            node.focus = focus;
            if enabled {
                node.data.add_action(Action::Click);
            } else {
                node.data.set_disabled();
            }
            frame.wrap(node, element).into_any_element()
        }
        (Err(error), _) | (_, Err(error)) => {
            frame.reject(error);
            element.into_any_element()
        }
    }
}

impl Root {
    pub(crate) fn handle_files_row(
        &mut self,
        action: &SemanticAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(action.kind, SemanticActionKind::Click)
            || self.settings.open
            || self.dialogs.current.is_some()
            || !self.files_source_current()
        {
            return false;
        }
        let Some(files) = self.files.panel.as_ref().filter(|files| {
            files.visible && files.browser && !files.busy() && files.pending_file_action.is_none()
        }) else {
            return false;
        };
        let frame = self.semantics.context.frame();
        let targets = files
            .listing
            .iter()
            .chain(
                files
                    .tree
                    .branches
                    .values()
                    .filter_map(|(_, branch)| match branch {
                        Branch::Ready(list) => Some(list),
                        _ => None,
                    }),
            );
        // Only drawn rows are in the accessibility tree, and each has a focus handle.
        let drawn = files.tree.focus.borrow();
        for entry in targets
            .flat_map(|list| &list.entries)
            .filter(|entry| drawn.contains_key(&entry.path))
        {
            if entry.kind == EntryKind::Directory
                && frame.id_for(&enter_key(&entry.path)).ok() == Some(action.target)
            {
                let path = entry.path.clone();
                drop(drawn);
                self.list_files(path, cx);
                return true;
            }
            if entry.kind != EntryKind::Other
                && frame.id_for(&row_key(&entry.path)).ok() == Some(action.target)
            {
                if let Some(focus) = frame.focus_handle(action.target) {
                    window.focus(&focus);
                }
                let (kind, path) = (entry.kind, entry.path.clone());
                drop(drawn);
                activate(self, kind, path, cx);
                return true;
            }
        }
        drop(drawn);
        if let Some((path, _)) = files.tree.branches.iter().find(|(path, (_, branch))| {
            matches!(branch, Branch::Failed(_))
                && frame.id_for(&retry_key(path)).ok() == Some(action.target)
        }) {
            self.load_file_branch(path.clone(), cx);
            return true;
        }
        false
    }
}

pub(super) fn activate(root: &mut Root, kind: EntryKind, path: String, cx: &mut Context<Root>) {
    match kind {
        EntryKind::Directory => root.toggle_file_branch(path, cx),
        EntryKind::File | EntryKind::Symlink => root.request_open_file(path, cx),
        EntryKind::Other => {}
    }
}
