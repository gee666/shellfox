//! Small strip controls shared by the local and peer workspaces. Callers add
//! focus, click handling and semantics.
use super::level::Badge;
use crate::{
    assets::{icon_button, icon_sized, tooltip},
    theme::Palette,
    workspace::tabs::activity::status_color,
};
use gpui::{Div, SharedString, Stateful, div, prelude::*, px};
use shellfox_core::TabId;

pub(crate) fn tree_shortcut_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "Tabs tree (⌘⇧Y)"
    } else {
        "Tabs tree (Ctrl+Shift+Y)"
    }
}

pub(crate) fn count_label(count: usize) -> String {
    match count {
        1 => "1 subtab".into(),
        count => format!("{count} subtabs"),
    }
}

/// Width the badge takes in a tab: glyph, gap, digits, padding and margin.
pub(crate) fn badge_width(count: usize) -> f32 {
    22. + 6. * count.to_string().len() as f32
}

/// The branch glyph and subtab count, tinted by the most urgent status below.
pub(crate) fn badge(id: TabId, badge: Badge, palette: Palette) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("subtab-badge-{id}")))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .h(px(16.))
        .px(px(3.))
        .rounded(px(3.))
        .text_size(px(10.))
        .text_color(status_color(badge.state, palette))
        .cursor_pointer()
        .hover(|style| style.bg(palette.hover))
        .tooltip(tooltip(count_label(badge.count), palette))
        .child(icon_sized("tabs-tree", 10.))
        .child(badge.count.to_string())
}

/// The accent back button that leaves for the top level.
pub(crate) fn to_top_button(id: &'static str, label: &str, palette: Palette) -> Stateful<Div> {
    icon_button(id, "back", palette)
        .ml(px(2.))
        .text_color(palette.accent)
        .tooltip(tooltip(label.to_owned(), palette))
}

pub(crate) fn up_button(id: &'static str, label: &str, palette: Palette) -> Stateful<Div> {
    icon_button(id, "up", palette).tooltip(tooltip(label.to_owned(), palette))
}

/// Accent while the current top-level tab has subtabs.
pub(crate) fn tree_button(
    id: &'static str,
    open: bool,
    has_subtabs: bool,
    palette: Palette,
) -> Stateful<Div> {
    icon_button(id, "tabs-tree", palette)
        .tooltip(tooltip(tree_shortcut_hint(), palette))
        .when(has_subtabs, |button| button.text_color(palette.accent))
        .when(open, |button| button.bg(palette.hover))
}

/// A thin separator after the level buttons.
pub(crate) fn nav_divider(palette: Palette) -> Div {
    div()
        .flex_none()
        .w(px(1.))
        .h(px(16.))
        .mx(px(3.))
        .bg(palette.border)
}
