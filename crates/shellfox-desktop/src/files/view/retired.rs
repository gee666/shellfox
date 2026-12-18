//! Files whose source was retired while a draft was open. The draft is kept
//! until the user resumes it on its source or discards it.
use super::{Control, text_button};
use crate::{accessibility::SemanticAction, files::Files, root::Root, theme::Palette};
use gpui::{AnyElement, Context, div, prelude::*, px};

const CONTROLS: [Control; 3] = [
    Control::ResumeDraft,
    Control::CancelOriginal,
    Control::DiscardDraft,
];

impl Root {
    pub(super) fn retired_files_panel(
        &self,
        files: &Files,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut panel = div()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                "Document source retired. The original draft is retained; \
                 it will not be saved to the selected source.",
            )
            .when_some(files.document_error.clone(), |panel, error| {
                panel.child(error)
            });
        if self.can_resume_file_draft(cx) {
            panel = panel.child(self.retired_button(
                Control::ResumeDraft,
                ("resume-file-draft", "Resume draft"),
                palette,
                cx,
            ));
        }
        panel = panel.child(if files.busy() {
            self.retired_button(
                Control::CancelOriginal,
                ("cancel-retired-files", "Cancel original operation"),
                palette,
                cx,
            )
        } else {
            self.retired_button(
                Control::DiscardDraft,
                (
                    "discard-retired-files",
                    "Discard old draft and switch Files",
                ),
                palette,
                cx,
            )
        });
        self.semantic_region(
            "root/files",
            crate::accessibility::Role::Pane,
            "File sidebar",
            panel,
        )
    }

    fn retired_button(
        &self,
        control: Control,
        (id, name): (&'static str, &'static str),
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = text_button(id, name, palette).on_click(cx.listener(move |root, _, _, cx| {
            root.press_retired_files(control, cx);
        }));
        control.wrap(self, name, true, None, button)
    }

    /// Runs a retired-Files control from a click or an accessibility action.
    /// Returns false when the target is not one of them or the state moved on.
    pub(super) fn handle_retired_files_control(
        &mut self,
        action: &SemanticAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let frame = self.semantics.context.frame();
        CONTROLS
            .into_iter()
            .find(|control| frame.id_for(control.key()).ok() == Some(action.target))
            .is_some_and(|control| self.press_retired_files(control, cx))
    }

    fn press_retired_files(&mut self, control: Control, cx: &mut Context<Self>) -> bool {
        let Some(busy) = self
            .files
            .panel
            .as_ref()
            .filter(|files| files.visible && !self.files_source_current())
            .map(Files::busy)
        else {
            return false;
        };
        match control {
            Control::ResumeDraft if self.can_resume_file_draft(cx) => self.resume_file_draft(cx),
            Control::CancelOriginal if busy => self.cancel_file_operation(cx),
            Control::DiscardDraft if !busy => self.discard_retired_files(cx),
            _ => return false,
        }
        true
    }
}
