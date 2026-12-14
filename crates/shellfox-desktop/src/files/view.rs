use crate::{
    assets::icon,
    files::resizer::{ResizeAxis, files_resizer},
    root::Root,
    theme::Palette,
};
use gpui::{AnyElement, Context, Div, Stateful, Window, div, prelude::*, px};
mod browser;
mod controls;
mod header;
pub(super) mod image_zoom;
use controls::Control;
pub(crate) mod confirmation;
mod document;
pub(super) mod picker;
mod transfer_view;

fn control(
    id: impl Into<gpui::SharedString>,
    name: &'static str,
    palette: Palette,
) -> Stateful<Div> {
    icon_button(id, name, palette, true)
}

fn icon_button(
    id: impl Into<gpui::SharedString>,
    name: &'static str,
    palette: Palette,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .when(enabled, |style| {
            style
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(palette.hover).text_color(palette.accent))
        })
        .when(!enabled, |style| style.opacity(0.4))
        .border_1()
        .border_color(gpui::transparent_black())
        .focus(|style| style.border_color(palette.accent))
        .rounded(px(2.))
        .w(px(24.))
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .text_color(palette.muted)
        .child(icon(name).size(px(match name {
            "save" | "reload" | "maximize" | "restore" | "wrap" => 14.,
            "file-upload" | "file-download" => 15.,
            _ => 16.,
        })))
}
fn text_button(id: &'static str, label: &'static str, palette: Palette) -> Stateful<Div> {
    text_button_enabled(id, label, palette, true)
}

fn text_button_enabled(
    id: &'static str,
    label: &'static str,
    palette: Palette,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .when(enabled, |style| {
            style
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(palette.hover))
        })
        .when(!enabled, |style| style.opacity(0.4))
        .focus(|style| style.border_color(palette.accent))
        .h(px(24.))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .rounded(px(2.))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(label)
}
impl Root {
    pub(crate) fn with_peer_files(
        &self,
        terminal: impl IntoElement,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self
            .files
            .panel
            .as_ref()
            .is_some_and(|f| f.visible && f.source == self.peers.selected);
        div()
            .relative()
            .flex()
            .size_full()
            .child(terminal)
            .when(shown, |view| {
                let panel = self.files_panel(palette, window, cx);
                if self.files_narrow(window) {
                    view.child(div().absolute().inset_0().child(panel))
                } else {
                    view.child(panel)
                }
            })
            .into_any_element()
    }

    /// The Files pane as a cached view sized like the panel it renders.
    pub(crate) fn files_region(
        &self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(files) = self
            .files
            .panel
            .as_ref()
            .filter(|files| files.visible && self.files_source_current())
        else {
            return self.files_panel(palette, window, cx);
        };
        self.files.html_preview.place();
        div()
            .w(px(self.files_width(files, window)))
            .h_full()
            .min_w_0()
            .min_h_0()
            .flex_shrink_0()
            .child(self.pane(crate::root::panes::PaneKind::Files, cx))
            .into_any_element()
    }

    /// Renders inside the cached Files pane, so it settles the HTML preview itself.
    pub(crate) fn files_pane(
        &self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.files.html_preview.begin_render();
        let panel = self.files_panel(palette, window, cx);
        self.files.html_preview.end_render(self.files_covered());
        panel
    }

    fn files_width(&self, files: &crate::files::Files, window: &Window) -> f32 {
        let max = (self.workspace_width(window) - 200.).max(0.);
        if files.maximized {
            f32::from(window.viewport_size().width)
        } else if self.files_narrow(window) {
            self.workspace_width(window)
        } else {
            files.width.clamp(300f32.min(max), max)
        }
    }

    pub(crate) fn files_panel(
        &self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(files) = self.files.panel.as_ref().filter(|files| files.visible) else {
            return div().into_any_element();
        };
        if !self.files_source_current() {
            return div().p(px(8.)).flex().flex_col().gap(px(6.))
                .child("Document source retired. The original draft is retained; it will not be saved to the selected source.")
                .when_some(files.document_error.clone(), |panel, error| panel.child(error))
                .when(self.can_resume_file_draft(cx), |panel| {
                    panel.child(
                        text_button("resume-file-draft", "Resume draft", palette)
                            .on_click(cx.listener(|root, _, _, cx| root.resume_file_draft(cx))),
                    )
                })
                .when(files.busy(),|panel|panel.child(text_button("cancel-retired-files","Cancel original operation",palette).on_click(cx.listener(|root,_,_,cx|root.cancel_file_operation(cx)))))
                .when(!files.busy(),|panel|panel.child(text_button("discard-retired-files","Discard old draft and switch Files",palette).on_click(cx.listener(|root,_,_,cx|root.discard_retired_files(cx)))))
                .into_any_element();
        }
        let narrow = self.files_narrow(window);
        let width = self.files_width(files, window);
        let mut panel = div()
            .relative()
            .track_focus(&files.panel_focus)
            .occlude()
            .on_key_down(|event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key != "tab" {
                    return;
                }
                if event.keystroke.modifiers.shift {
                    window.focus_prev();
                } else {
                    window.focus_next();
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .w(px(width))
            .h_full()
            .min_w_0()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(palette.panel)
            .text_size(px(12.))
            .when(!files.maximized && !narrow, |style| {
                style.pl(px(4.)).border_l_1().border_color(palette.border)
            });
        if !files.maximized && !narrow {
            panel = panel.child(files_resizer(
                ResizeAxis::Width,
                palette,
                &files.width_focus,
                cx,
            ));
        }
        panel = panel.child(self.files_header(files, palette, narrow, cx));
        if files.browser {
            panel = panel.child(self.file_browser(palette, window, cx));
        }
        let document_width = width - if files.maximized || narrow { 0. } else { 5. };
        if files.has_document() || !files.browser {
            panel = panel.child(self.file_document(palette, document_width, window, cx));
        }
        if let Some(confirmation) = self.file_confirmation(palette, window, cx) {
            panel = panel.child(confirmation);
        }
        self.semantic_region(
            "root/files",
            crate::accessibility::Role::Pane,
            "File sidebar",
            panel,
        )
    }
}
