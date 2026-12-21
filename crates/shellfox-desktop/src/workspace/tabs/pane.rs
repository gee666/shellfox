use super::scroll::TabFocus;
use crate::root::panes::PaneKind;
use crate::{
    assets::{icon_button, tooltip},
    chrome::{pane_action, pane_notice},
    root::Root,
    subtabs::{self, TreeModel},
    theme::Palette,
};
use gpui::{AnyElement, Context, Window, div, prelude::*, px};

impl Root {
    pub(crate) fn terminal_workspace(
        &self,
        window: &mut Window,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.is_local_source() {
            return self.peer_workspace(palette, window, cx);
        }
        let mut area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col();
        if let Some(id) = self.selected_tab() {
            if let Some(view) = self.tabs.views.get(&id) {
                area = area.child(view.clone());
            } else if let Some(error) = self.tabs.failures.get(&id) {
                // The reason is in the status dot's label; the pane only offers the way back.
                let taking = self.tabs.attaching.contains(&id);
                let notice = pane_notice(palette);
                area = area.child(if error.control_required {
                    notice
                        .child("Another client is controlling this terminal")
                        .child(
                            pane_action("take-unattached-terminal", "Take it", palette)
                                .when(taking, |button| button.opacity(0.5))
                                .when(!taking, |button| {
                                    button.on_click(cx.listener(move |root, _, window, cx| {
                                        root.attach_local_view(
                                            id,
                                            Some(crate::terminal::TerminalRecovery::TakeControl),
                                            window,
                                            cx,
                                        );
                                    }))
                                }),
                        )
                } else {
                    notice.child(
                        pane_action("retry-unattached-terminal", "Reconnect", palette)
                            .when(taking, |button| button.opacity(0.5))
                            .when(!taking, |button| {
                                button.on_click(cx.listener(|root, _, window, cx| {
                                    root.ensure_terminal(window, cx)
                                }))
                            }),
                    )
                });
            } else {
                // Attaching, or about to: the render hook starts it.
                let loading = crate::renderer::terminal_loading(palette.accent);
                area = match self
                    .tabs
                    .pending
                    .as_ref()
                    .filter(|pending| pending.tab == id)
                {
                    Some(pending) => area.child(
                        div()
                            .size_full()
                            .track_focus(&pending.focus)
                            .on_key_down(
                                cx.listener(|root, event, _, cx| root.pending_key(event, cx)),
                            )
                            .child(loading),
                    ),
                    None => area.child(loading),
                };
            }
        } else {
            area = area.child(self.empty_workspace(palette, window));
        }
        let terminal = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .child(
                div()
                    .h(px(30.))
                    .min_w_0()
                    .flex_shrink_0()
                    .child(self.pane(PaneKind::TabStrip, cx)),
            )
            .children(self.resource_guard_banner(palette))
            .child(area)
            .when(
                matches!(
                    self.dialogs.current,
                    Some(crate::dialogs::Dialog::CloseTab(_))
                ),
                |workspace| workspace.child(self.render_tab_close_confirmation(palette, cx)),
            );
        let mut region = div().relative().flex().size_full().child(terminal);
        let side = if self.files.panel.as_ref().is_some_and(|files| files.visible) {
            Some(self.files_region(palette, window, cx))
        } else {
            self.subtab_panel(palette, window, cx)
        };
        if let Some(side) = side {
            region = if self.files_narrow(window) {
                region.child(div().absolute().inset_0().child(side))
            } else {
                region.child(side)
            };
        }
        region.into_any_element()
    }

    /// The tab strip pane: terminal tabs, New terminal, and the Files and folder buttons.
    pub(crate) fn tab_strip(
        &self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .sessions
                .iter()
                .find(|session| Some(session.id) == self.selected_session())
        });
        let mut strip = div()
            .size_full()
            .flex()
            .items_center()
            .on_key_down(cx.listener(Self::tab_traversal))
            .bg(palette.sidebar)
            .border_b_1()
            .border_color(palette.border);
        let model = session.and_then(|_| self.local_tree_model(cx));
        if let (Some(session), Some(model)) = (session, &model) {
            strip = strip
                .children(self.local_level_nav(model, palette, cx))
                .child(self.render_terminal_tabs(session, model, window, palette, cx));
            let can_add = self.local_can_add(session);
            let can_open_menu =
                self.local_accepts_tabs(session) && !self.workspace.profiles.is_empty();
            let key = TabFocus::NewTerminal;
            let new_tab = icon_button("new-tab", "plus", palette)
                .mx(px(4.))
                .tooltip(tooltip(
                    "New terminal. Right-click to choose a shell.",
                    palette,
                ))
                .when(!can_add, |button| {
                    button.opacity(0.4).cursor(gpui::CursorStyle::Arrow)
                })
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                        if can_open_menu {
                            root.open_profile_menu(event.position, window, cx);
                        }
                        cx.stop_propagation();
                    }),
                );
            let focus = can_add.then(|| self.tabs.scroll.control_focus(key, cx).tab_stop(true));
            strip = strip.child(self.tab_strip_control(
                key,
                "New terminal",
                new_tab,
                focus,
                palette,
                cx,
            ));
        }
        let files_available = matches!(
            cx.try_global::<crate::editor_composition::EditorOutcome>(),
            Some(crate::editor_composition::EditorOutcome::Ready(_))
        );
        strip = strip.child(div().flex_1());
        if let Some(model) = &model {
            strip = strip.child(self.local_tree_toggle(model, palette, cx));
        }
        if files_available || session.is_none() {
            strip = strip.child(self.render_files_toggle(files_available, palette, cx));
        }
        if files_available && session.is_some() {
            let folder_available =
                self.selected_tab().is_some_and(|id| {
                    self.tabs.views.get(&id).is_some_and(|view| {
                        view.read(cx).runtime_phase() == Some(shellfox_runtime::Phase::Active)
                    })
                }) && !self.files.panel.as_ref().is_some_and(|files| files.busy());
            let key = TabFocus::Folder;
            let button = icon_button("open-terminal-folder", "folder-terminal", palette)
                .tooltip(tooltip("Open terminal folder", palette))
                .when(!folder_available, |button| button.opacity(0.4));
            let focus =
                folder_available.then(|| self.tabs.scroll.control_focus(key, cx).tab_stop(true));
            strip = strip.child(self.tab_strip_control(
                key,
                "Open terminal folder",
                button,
                focus,
                palette,
                cx,
            ));
        }
        strip.into_any_element()
    }

    /// To top and Up, shown below the top level.
    fn local_level_nav(
        &self,
        model: &TreeModel,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let level = model.level();
        let mut nav = Vec::new();
        if let Some(root) = level.to_top {
            let name = format!("Back to {}", model.title(root));
            let button = subtabs::to_top_button("subtabs-to-top", &name, palette);
            let focus = self
                .tabs
                .scroll
                .control_focus(TabFocus::ToTop, cx)
                .tab_stop(true);
            nav.push(self.tab_strip_control(
                TabFocus::ToTop,
                name,
                button,
                Some(focus),
                palette,
                cx,
            ));
        }
        if let Some(parent) = level.up {
            let name = format!("Up to {}", model.title(parent));
            let button = subtabs::up_button("subtabs-up", &name, palette);
            let focus = self
                .tabs
                .scroll
                .control_focus(TabFocus::Up, cx)
                .tab_stop(true);
            nav.push(self.tab_strip_control(TabFocus::Up, name, button, Some(focus), palette, cx));
        }
        if !nav.is_empty() {
            nav.push(subtabs::nav_divider(palette).into_any_element());
        }
        nav
    }

    fn local_tree_toggle(
        &self,
        model: &TreeModel,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let has_subtabs = model
            .root()
            .is_some_and(|root| model.tree.descendant_count(root) > 0);
        let button = subtabs::tree_button(
            "toggle-subtabs",
            self.subtab_panel_shown(),
            has_subtabs,
            palette,
        );
        let focus = self
            .tabs
            .scroll
            .control_focus(TabFocus::Tree, cx)
            .tab_stop(true);
        self.tab_strip_control(
            TabFocus::Tree,
            "Tabs tree",
            button,
            Some(focus),
            palette,
            cx,
        )
    }
}
