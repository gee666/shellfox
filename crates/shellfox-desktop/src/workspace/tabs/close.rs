use crate::{dialogs::Dialog, root::Root, theme::Palette, workspace::AfterAction};
use gpui::{AnyElement, Context, Window, div, prelude::*, px};
use shellfox_core::{TabId, TerminalIdentity};
use shellfox_service::native::NativeAction;

pub(super) struct CloseButton {
    pub(super) target: TerminalIdentity,
    pub(super) visible: bool,
    pub(super) locked: bool,
}

impl Root {
    pub(super) fn tab_close_button(
        &self,
        state: CloseButton,
        title: &str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = super::scroll::TabFocus::Close(state.target);
        let button = crate::assets::icon_button_sized(
            format!("close-{}", state.target.tab_id),
            "close",
            24.,
            12.,
            palette,
        )
        .mt(px(2.))
        .mr(px(2.))
        .when(!state.visible, |button| {
            button
                .opacity(0.)
                .group_hover("terminal-tab", |style| style.opacity(1.))
        })
        .when(state.locked, |button| {
            button.cursor(gpui::CursorStyle::Arrow)
        });
        let focus = (!state.locked).then(|| self.tabs.scroll.control_focus(key, cx).tab_stop(true));
        self.tab_strip_control(
            key,
            format!("Close terminal {title}"),
            button,
            focus,
            palette,
            cx,
        )
    }

    pub(crate) fn request_tab_close(
        &mut self,
        target: TerminalIdentity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.close.closing || self.dialogs.user_action_pending || self.dialogs.current.is_some()
        {
            return;
        }
        if self.tab_close_identity(target.tab_id) != Some(target) {
            self.notifications
                .error("Terminal generation is no longer current.".into());
            cx.notify();
            return;
        }
        let closing = self.local_subtree(target.tab_id);
        if closing.iter().any(|tab| self.wsl_tab_has_draft(*tab, cx)) {
            self.notifications
                .error("Save or close this tab's Files draft before closing the terminal.".into());
            cx.notify();
            return;
        }
        if self.close_prompt(target.tab_id).is_some() {
            self.dialogs.current = Some(Dialog::CloseTab(target));
            self.dialogs.modal_focus.focus(window);
            cx.notify();
        } else {
            self.submit_native(
                NativeAction::CloseTerminal(target),
                AfterAction::Mutation,
                window,
                cx,
            );
        }
    }

    pub(crate) fn render_tab_close_confirmation(
        &self,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(Dialog::CloseTab(target)) = self.dialogs.current else {
            return div().into_any_element();
        };
        let title = self.local_tab(target.tab_id).map_or_else(
            || "Close terminal?".to_owned(),
            |tab| format!("Close terminal {}?", self.display_tab_title(tab)),
        );
        let prompt = self
            .close_prompt(target.tab_id)
            .unwrap_or_else(|| title.clone());
        self.close_confirmation(title, prompt, palette, cx)
    }

    /// The tab, its viewable subtabs included, that closing it ends.
    fn local_subtree(&self, id: TabId) -> Vec<TabId> {
        self.selected_session()
            .and_then(|session| self.local_session(session))
            .map(|session| self.local_tree(session).subtree(id))
            .filter(|subtree| !subtree.is_empty())
            .unwrap_or_else(|| vec![id])
    }

    fn local_tab(&self, id: TabId) -> Option<&shellfox_core::Tab> {
        self.snapshot
            .as_ref()?
            .sessions
            .iter()
            .flat_map(|session| &session.tabs)
            .find(|tab| tab.id == id)
    }

    fn close_prompt(&self, id: TabId) -> Option<String> {
        let closing = self.local_subtree(id);
        let title = self
            .local_tab(id)
            .map_or("", |tab| self.display_tab_title(tab));
        let agents = closing.iter().any(|tab| self.tab_has_agents(*tab));
        crate::subtabs::close_prompt(title, closing.len() - 1, agents)
    }

    /// The inline card that confirms closing a tab, local or on a peer.
    pub(crate) fn close_confirmation(
        &self,
        title: String,
        prompt: String,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let pending = self.dialogs.user_action_pending;
        let card = div()
            .id("confirm-close-terminal")
            .absolute()
            .top(px(36.))
            .left(px(8.))
            .max_w_full()
            .occlude()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .rounded(px(6.))
            .shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.4),
                offset: gpui::point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
            }])
            .on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => root.dismiss_dialog(window, cx),
                    "tab" if event.keystroke.modifiers.shift => window.focus_prev(),
                    "tab" => window.focus_next(),
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }))
            .child(prompt)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(4.))
                    .child(
                        crate::dialogs::dialog_button("close-terminal", "Close", palette)
                            .track_focus(&self.dialogs.modal_focus)
                            .tab_index(0)
                            .focus(|style| style.border_color(palette.accent))
                            .when(pending, |button| button.opacity(0.4))
                            .when(!pending, |button| {
                                button
                                    .on_click(cx.listener(|root, _, window, cx| {
                                        root.confirm_dialog(window, cx);
                                    }))
                                    .on_key_down(cx.listener(
                                        |root, event: &gpui::KeyDownEvent, window, cx| {
                                            if matches!(
                                                event.keystroke.key.as_str(),
                                                "enter" | "space"
                                            ) {
                                                root.confirm_dialog(window, cx);
                                                cx.stop_propagation();
                                            }
                                        },
                                    ))
                            }),
                    )
                    .child(
                        crate::dialogs::dialog_button("cancel-close-terminal", "Cancel", palette)
                            .focusable()
                            .tab_index(0)
                            .focus(|style| style.border_color(palette.accent))
                            .on_click(
                                cx.listener(|root, _, window, cx| root.dismiss_dialog(window, cx)),
                            )
                            .on_key_down(cx.listener(
                                |root, event: &gpui::KeyDownEvent, window, cx| {
                                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                        root.dismiss_dialog(window, cx);
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    }
                                },
                            )),
                    ),
            );
        let frame = self.semantics.context.frame();
        match frame.id_for("workspace/close-terminal") {
            Ok(node) => frame
                .wrap(
                    crate::accessibility::SemanticNode::new(
                        node,
                        Some(frame.root_id()),
                        crate::accessibility::Role::Dialog,
                        title,
                    ),
                    card,
                )
                .into_any_element(),
            Err(error) => {
                frame.reject(error);
                card.into_any_element()
            }
        }
    }
}
