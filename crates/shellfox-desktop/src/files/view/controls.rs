use crate::{
    accessibility::{Action, Role, SemanticAction, SemanticActionKind, SemanticNode},
    editor_composition::EditorOutcome,
    files::{pending::FileAction, transfer::TransferDirection},
    root::Root,
};
use gpui::{AnyElement, Context, FocusHandle, IntoElement, Window};

#[derive(Clone, Copy)]
pub(super) enum Control {
    Browse,
    SubmitPath,
    Browser,
    Close,
    CloseDocument,
    Maximize,
    CopyPath,
    CopySearchedPath,
    NewFile,
    Save,
    Source,
    Preview,
    Scripts,
    Upload,
    Download,
    CancelTransfer,
    ResumeDraft,
    CancelOriginal,
    DiscardDraft,
}

impl Control {
    const ALL: [Self; 16] = [
        Self::Browse,
        Self::SubmitPath,
        Self::Browser,
        Self::Close,
        Self::CloseDocument,
        Self::Maximize,
        Self::CopyPath,
        Self::CopySearchedPath,
        Self::NewFile,
        Self::Save,
        Self::Source,
        Self::Preview,
        Self::Scripts,
        Self::Upload,
        Self::Download,
        Self::CancelTransfer,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Browse => "files/browse",
            Self::SubmitPath => "files/submit-path",
            Self::Browser => "files/browser-toggle",
            Self::CloseDocument => "files/close-document",
            Self::Close => "files/close",
            Self::Maximize => "files/maximize",
            Self::CopyPath => "files/copy-path",
            Self::CopySearchedPath => "files/copy-searched-path",
            Self::NewFile => "files/new-file",
            Self::Save => "files/save",
            Self::Source => "files/text-source",
            Self::Preview => "files/text-preview",
            Self::Scripts => "files/html-scripts",
            Self::Upload => "files/upload",
            Self::Download => "files/download",
            Self::CancelTransfer => "files/cancel-transfer",
            Self::ResumeDraft => "files/resume-draft",
            Self::CancelOriginal => "files/cancel-original",
            Self::DiscardDraft => "files/discard-draft",
        }
    }

    pub(super) fn wrap<E: IntoElement>(
        self,
        root: &Root,
        name: &'static str,
        enabled: bool,
        focus: Option<&FocusHandle>,
        element: E,
    ) -> AnyElement {
        let frame = root.semantics.context.frame();
        match (frame.id_for(self.key()), frame.id_for("root/files")) {
            (Ok(id), Ok(parent)) => {
                let mut node = SemanticNode::new(id, Some(parent), Role::Button, name);
                if enabled {
                    node.data.add_action(Action::Click);
                    node.focus = focus.cloned();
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
}

impl Root {
    pub(crate) fn handle_files_control(
        &mut self,
        action: &SemanticAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(action.kind, SemanticActionKind::Click)
            || self.settings.open
            || self.dialogs.current.is_some()
        {
            return false;
        }
        if !self.files_source_current() {
            return self.handle_retired_files_control(action, cx);
        }
        let Some(files) = self
            .files
            .panel
            .as_ref()
            .filter(|files| files.visible && files.pending_file_action.is_none())
        else {
            return false;
        };
        let frame = self.semantics.context.frame();
        let Some(control) = Control::ALL
            .into_iter()
            .find(|control| frame.id_for(control.key()).ok() == Some(action.target))
        else {
            if !files.browser || files.busy() {
                return false;
            }
            let location = files.location.read(cx);
            if location.is_composing() || !location.is_focused(window) {
                return false;
            }
            if let Some(index) = files
                .completion
                .state
                .visible(&location.text)
                .iter()
                .position(|value| {
                    let key = crate::files::completion::completion_key(value);
                    frame.id_for(&key).ok() == Some(action.target)
                })
            {
                self.choose_file_completion(index, window, cx);
                return true;
            }
            return false;
        };
        let can_transfer = !files.backend.is_local()
            && files.transfer.is_none()
            && files.listing.is_some()
            && matches!(
                cx.try_global::<EditorOutcome>(),
                Some(EditorOutcome::Ready(_))
            );
        match control {
            Control::Browse if files.browser && files.backend.is_local() && !files.busy() => {
                files.browser_focus.browse.focus(window);
                self.browse_files(window, cx);
            }
            Control::SubmitPath if files.browser && !files.busy() => self.submit_file_path(cx),
            Control::Browser => self.toggle_file_browser(window, cx),
            Control::CloseDocument if files.has_document() && !files.busy() => {
                self.request_file_action(FileAction::CloseDocument, cx)
            }
            Control::Close => self.request_file_action(FileAction::Hide, cx),
            Control::Maximize if !self.files_narrow(window) || files.maximized => {
                self.toggle_file_maximized(window, cx)
            }
            Control::CopyPath if files.opened_path().is_some() => self.copy_open_file_path(cx),
            Control::CopySearchedPath if files.link_error.is_some() => {
                self.copy_link_error_path(cx)
            }
            Control::NewFile
                if files.browser
                    && !files.busy()
                    && (files.new_file.is_some() || files.listing.is_some()) =>
            {
                self.toggle_new_file(window, cx)
            }
            Control::Save
                if !files.busy()
                    && files
                        .editor
                        .as_ref()
                        .is_some_and(|editor| editor.dirty(cx) && !editor.reload_required) =>
            {
                self.save_file(cx)
            }
            Control::Source | Control::Preview
                if files
                    .editor
                    .as_ref()
                    .and_then(|editor| editor.text_preview.as_ref())
                    .is_some() =>
            {
                self.set_file_preview(matches!(control, Control::Preview), cx);
            }
            Control::Scripts
                if files
                    .editor
                    .as_ref()
                    .and_then(|editor| editor.text_preview.as_ref())
                    .is_some_and(|preview| preview.html() && preview.showing) =>
            {
                self.toggle_file_scripts(cx);
            }
            Control::Upload if can_transfer => {
                self.begin_file_transfer(TransferDirection::Upload, window, cx)
            }
            Control::Download
                if can_transfer
                    && files
                        .opened_path()
                        .or(files.document_path.as_deref())
                        .is_some() =>
            {
                self.begin_file_transfer(TransferDirection::Download, window, cx);
            }
            Control::CancelTransfer if files.transfer.is_some() => self.cancel_file_transfer(cx),
            _ => return false,
        }
        true
    }
}
