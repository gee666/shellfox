//! The context menu of a tab, in the strip or the tree panel.
use super::TabSource;
use crate::{root::Root, theme::Palette};
use gpui::{AnyElement, Context, FocusHandle, Pixels, Point, Window, div, prelude::*, px};
use shellfox_core::TabId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuItem {
    Rename,
    NewSubtab,
    MoveLeft,
    MoveRight,
    Close,
}

impl MenuItem {
    fn label(self) -> &'static str {
        match self {
            Self::Rename => "Rename terminal",
            Self::NewSubtab => "New subtab",
            Self::MoveLeft => "Move left",
            Self::MoveRight => "Move right",
            Self::Close => "Close",
        }
    }
}

pub(crate) struct TabMenu {
    pub(super) source: TabSource,
    pub(super) id: TabId,
    items: Vec<MenuItem>,
    position: Point<Pixels>,
    previous_focus: Option<FocusHandle>,
    selected: usize,
    keyboard: bool,
}

impl TabMenu {
    pub(crate) fn new(
        source: TabSource,
        id: TabId,
        items: Vec<MenuItem>,
        position: Point<Pixels>,
    ) -> Self {
        Self {
            source,
            id,
            items,
            position,
            previous_focus: None,
            selected: 0,
            keyboard: false,
        }
    }

    pub(crate) fn with_keyboard_focus(mut self) -> Self {
        self.keyboard = true;
        self
    }
}

impl Root {
    pub(crate) fn open_tab_menu(
        &mut self,
        mut menu: TabMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tab_source_current(&menu.source, cx) {
            return;
        }
        menu.previous_focus = if let Some(previous) = self.tabs.menu.take() {
            previous.previous_focus
        } else {
            window.focused(cx)
        };
        let enabled = self.tab_menu_enabled(&menu, cx);
        menu.selected = enabled.iter().position(|item| *item).unwrap_or(0);
        self.dialogs.modal_focus.focus(window);
        self.tabs.menu = Some(menu);
        cx.notify();
    }

    fn tab_menu_enabled(&self, menu: &TabMenu, cx: &Context<Self>) -> Vec<bool> {
        let current = self.tab_source_current(&menu.source, cx);
        menu.items
            .iter()
            .map(|&item| current && self.tab_action_enabled(&menu.source, menu.id, item))
            .collect()
    }

    pub(crate) fn render_tab_menu(
        &self,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(menu) = self.tabs.menu.as_ref() else {
            return div().into_any_element();
        };
        let enabled = self.tab_menu_enabled(menu, cx);
        let viewport = window.viewport_size();
        let height = menu.items.len() as f32 * 28. + 10.;
        let x = f32::from(menu.position.x).clamp(4., (f32::from(viewport.width) - 148.).max(4.));
        let y = f32::from(menu.position.y).clamp(4., (f32::from(viewport.height) - height).max(4.));
        let keys = enabled.clone();
        let mut panel = div()
            .id("terminal-context-menu")
            .track_focus(&self.dialogs.modal_focus)
            .absolute()
            .occlude()
            .left(px(x))
            .top(px(y))
            .w(px(144.))
            .p(px(4.))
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
            .on_mouse_down_out(cx.listener(|root, _, window, cx| {
                root.dismiss_tab_menu(window, cx);
            }))
            .on_key_down(
                cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                    root.tab_menu_key(event, &keys, window, cx);
                }),
            );
        for (index, item) in menu.items.iter().enumerate() {
            panel = panel.child(
                div()
                    .id(("tab-menu-item", index))
                    .relative()
                    .w_full()
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .px(px(8.))
                    .text_size(px(12.))
                    .rounded(px(4.))
                    .text_color(palette.foreground)
                    .child(item.label())
                    .when(enabled[index], |row| {
                        row.cursor_pointer()
                            .when(menu.keyboard && menu.selected == index, |row| {
                                row.child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(palette.accent),
                                )
                            })
                            .hover(|style| style.bg(palette.hover).text_color(palette.foreground))
                            .on_click(cx.listener(move |root, _, window, cx| {
                                root.run_tab_menu_item(index, window, cx);
                            }))
                    })
                    .when(!enabled[index], |row| {
                        row.opacity(0.4).cursor(gpui::CursorStyle::Arrow)
                    }),
            );
        }
        panel.into_any_element()
    }

    fn tab_menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        enabled: &[bool],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "escape" => self.dismiss_tab_menu(window, cx),
            "tab" => {
                self.dismiss_tab_menu(window, cx);
                self.move_strip_focus(event.keystroke.modifiers.shift, window, cx);
            }
            "enter" | "space" => {
                if let Some(index) = self.tabs.menu.as_ref().map(|menu| menu.selected) {
                    self.run_tab_menu_item(index, window, cx);
                }
            }
            key @ ("home" | "end" | "up" | "down") => {
                let Some(menu) = &mut self.tabs.menu else {
                    return;
                };
                if let Some(index) = next_enabled(enabled, menu.selected, key) {
                    menu.selected = index;
                }
                menu.keyboard = true;
                cx.notify();
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(crate) fn dismiss_tab_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.tabs.menu.take() {
            if self.dialogs.modal_focus.is_focused(window)
                && let Some(focus) = menu.previous_focus
            {
                focus.focus(window);
            }
            cx.notify();
        }
    }

    fn run_tab_menu_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.tabs.menu else {
            return;
        };
        if !self
            .tab_menu_enabled(menu, cx)
            .get(index)
            .is_some_and(|on| *on)
        {
            return;
        }
        let (source, id, item) = (menu.source.clone(), menu.id, menu.items[index]);
        self.dismiss_tab_menu(window, cx);
        self.run_tab_action(source, id, item, window, cx);
    }
}

/// The enabled item an arrow, Home or End key moves to; arrows wrap.
fn next_enabled(enabled: &[bool], from: usize, key: &str) -> Option<usize> {
    let count = enabled.len();
    match key {
        "home" => enabled.iter().position(|on| *on),
        "end" => enabled.iter().rposition(|on| *on),
        "up" | "down" => (1..=count)
            .map(|step| {
                if key == "down" {
                    (from + step) % count
                } else {
                    (from + count * step - step) % count
                }
            })
            .find(|&index| enabled[index]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::next_enabled;

    #[test]
    fn arrows_skip_disabled_items_and_wrap() {
        let enabled = [true, false, true, false];
        assert_eq!(next_enabled(&enabled, 0, "down"), Some(2));
        assert_eq!(next_enabled(&enabled, 2, "down"), Some(0));
        assert_eq!(next_enabled(&enabled, 0, "up"), Some(2));
        assert_eq!(next_enabled(&enabled, 2, "up"), Some(0));
        assert_eq!(next_enabled(&enabled, 2, "home"), Some(0));
        assert_eq!(next_enabled(&enabled, 0, "end"), Some(2));
        assert_eq!(next_enabled(&[false, false], 0, "down"), None);
    }
}
