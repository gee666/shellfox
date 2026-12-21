use crate::{root::Root, theme::Palette};
use gpui::{Context, Div, Render, Window, div, prelude::*, px};

mod notifications;
pub(crate) mod text_selection;
pub(crate) use notifications::{
    Action, Condition, Notifications, hold_everywhere, release_everywhere,
};

#[cfg(target_os = "linux")]
mod linux_chrome;

pub(crate) fn button(
    id: impl Into<gpui::SharedString>,
    label: impl Into<gpui::SharedString>,
    palette: Palette,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .px_2()
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.))
        .rounded_sm()
        .cursor_pointer()
        .text_color(palette.muted)
        .hover(move |style| style.bg(palette.hover).text_color(palette.accent))
        .child(label.into())
}

/// The one action of an otherwise empty terminal pane: Take it, Reconnect.
pub(crate) fn pane_action(
    id: impl Into<gpui::SharedString>,
    label: impl Into<gpui::SharedString>,
    palette: Palette,
) -> gpui::Stateful<Div> {
    button(id, label, palette)
        .bg(palette.surface)
        .text_color(palette.foreground)
        .border_1()
        .border_color(palette.border)
        .rounded(px(4.))
}

/// Centers its children on the terminal background, hiding any stale screen.
pub(crate) fn pane_notice(palette: Palette) -> Div {
    div()
        .size_full()
        .bg(palette.background)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(palette.muted)
}

impl Root {
    pub(crate) fn palette(&self, cx: &gpui::App) -> Palette {
        self.snapshot
            .as_ref()
            .map(|s| Palette::new(&s.preferences.accent_color, &s.preferences.background_color))
            .or_else(|| {
                cx.try_global::<crate::startup_chrome::StartupPalette>()
                    .map(|colors| colors.palette)
            })
            .unwrap_or_else(|| Palette::new("#ec4899", "#111016"))
    }

    /// Whether menus, dialogs or Settings cover the Files pane, so its native HTML preview must hide.
    pub(crate) fn files_covered(&self) -> bool {
        self.close.closing
            || self.settings.open
            || self.dialogs.current.is_some()
            || self.sidebar.new_session_menu_open()
            || self.sidebar.session_menu.is_some()
            || self.tabs.profile_menu.is_some()
            || self.tabs.menu.is_some()
            || self
                .files
                .panel
                .as_ref()
                .is_some_and(|files| files.pending_file_action.is_some())
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_file_source(cx);
        cx.defer_in(window, |root, window, cx| root.after_render(window, cx));
        self.files.html_preview.begin_frame();
        let resize_root = cx.entity();
        let motion = gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _cx| {
                let root = resize_root.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        root.update(cx, |root, cx| root.resize_layout(event, window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        let palette = self.palette(cx);
        self.sync_field_palette(palette, cx);
        self.sync_dialog_edit_state(cx);
        self.sync_semantic_children(cx);
        if let Some(fixture) = &self.fixture {
            return self.finish_semantic_root(fixture.clone(), cx);
        }
        self.ensure_selected_views(window, cx);
        let mut content = div()
            .relative()
            .track_focus(&self.layout_focus)
            .tab_stop(false)
            .flex()
            .size_full()
            .overflow_hidden()
            .bg(palette.background)
            .text_color(palette.foreground)
            .font_family(crate::ui_font::family())
            .text_size(px(13.))
            .key_context(self.layout_key_context(cx))
            .on_action(cx.listener(Self::on_toggle_sessions))
            .on_action(cx.listener(Self::on_toggle_files))
            .on_action(cx.listener(Self::on_toggle_folders))
            .on_action(cx.listener(Self::on_toggle_tabs_tree))
            .child(motion);
        let maximized = self
            .files
            .panel
            .as_ref()
            .is_some_and(|files| files.visible && files.maximized);
        if !self.sidebar.visible || maximized {
            self.sidebar.list.begin_frame();
        }
        let body = if maximized {
            self.files_region(palette, window, cx)
        } else {
            self.layout_body(palette, window, cx)
        };
        #[cfg(target_os = "linux")]
        let body = match Self::linux_titlebar(palette, window, cx) {
            Some(title) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(title)
                .child(div().flex_1().min_h_0().w_full().child(body))
                .into_any_element(),
            None => body,
        };
        content = content.child(body);
        if self.close.closing && !matches!(self.dialogs.current, Some(crate::dialogs::Dialog::Quit))
        {
            content = content.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .track_focus(&self.dialogs.modal_focus)
                    .on_key_down(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    ),
            );
        }
        let new_session_menu = self.render_new_session_menu(palette, window, cx);
        self.files.html_preview.end_frame();
        content = content.children(new_session_menu);
        content = content.children(self.render_resource_guard_popover(palette, window, cx));
        if self.sidebar.session_menu.is_some() {
            content = content.child(self.render_session_menu(palette, window, cx));
        }
        if self.tabs.profile_menu.is_some() {
            content = content.child(self.render_profile_menu(palette, window, cx));
        }
        if self.tabs.menu.is_some() {
            content = content.child(self.render_tab_menu(palette, window, cx));
        }
        if self.dialogs.current.is_some()
            && !matches!(
                self.dialogs.current,
                Some(
                    crate::dialogs::Dialog::RenameTab { .. } | crate::dialogs::Dialog::CloseTab(_)
                )
            )
        {
            content = content.child(self.render_dialog(palette, window, cx));
        }
        content = content.child(self.render_notices(palette, window, cx));
        let weak = cx.weak_entity();
        content = content.child(
            gpui::canvas(
                |_, _, _| (),
                move |_, (), window, cx| {
                    window.defer(cx, move |window, cx| {
                        let _ =
                            weak.update(cx, |root, cx| root.poll_session_visibility(window, cx));
                    });
                },
            )
            .absolute()
            .inset_0(),
        );
        self.finish_semantic_root(content, cx)
    }
}
