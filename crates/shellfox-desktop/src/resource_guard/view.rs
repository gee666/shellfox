use super::model::{self, capacity, recent_log, summary};
use crate::{
    accessibility::{Role, SemanticAction, SemanticActionKind, SemanticNode},
    assets::tooltip,
    root::Root,
    theme::Palette,
};
use gpui::{AnyElement, Context, Hsla, Window, div, prelude::*, px};
use shellfox_core::TabId;
use shellfox_service::resource_guard::Level;

const KEY: &str = "root/resource-guard";
const WARN: u32 = 0xfacc15;
const CRITICAL: u32 = 0xfc8397;

fn level_color(level: Level, palette: Palette) -> Hsla {
    match level {
        Level::Normal => palette.muted,
        Level::Warn => palette.status_color(WARN),
        Level::Critical => palette.status_color(CRITICAL),
    }
}

fn dot(color: Hsla) -> gpui::Div {
    div().size(px(7.)).flex_shrink_0().rounded_full().bg(color)
}

impl Root {
    /// A dot coloured by the worst level, with the fullest resource when not
    /// normal. `compact` drops the text for the collapsed sidebar.
    pub(crate) fn resource_guard_indicator(
        &self,
        compact: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let status = self.resource_guard.shown()?;
        let level = status.level();
        let text = summary(status);
        let anchor = self.resource_guard.anchor.clone();
        let indicator = div()
            .id("resource-guard")
            .relative()
            .h(px(24.))
            .min_w(px(24.))
            .px(px(if compact { 0. } else { 4. }))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|style| style.bg(palette.hover))
            .text_size(px(11.))
            .text_color(level_color(level, palette))
            .child(dot(level_color(level, palette)))
            .when_some(text.clone().filter(|_| !compact), |indicator, text| {
                indicator.child(div().min_w_0().truncate().child(text))
            })
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, _, _| anchor.set(Some(bounds)),
                )
                .absolute()
                .inset_0(),
            )
            .when(!self.resource_guard.open, |indicator| {
                indicator.tooltip(tooltip(
                    text.clone().unwrap_or_else(|| "Resource guard".into()),
                    palette,
                ))
            })
            .on_click(cx.listener(|root, _, _, cx| root.toggle_resource_guard_popover(cx)));
        let frame = self.semantics.context.frame();
        let Ok(id) = frame.id_for(KEY) else {
            return Some(indicator.into_any_element());
        };
        let mut node = SemanticNode::new(id, Some(frame.root_id()), Role::Button, "Resource guard");
        node.data
            .set_description(text.unwrap_or_else(|| "Normal".into()));
        node.data.set_expanded(self.resource_guard.open);
        node.data.add_action(accesskit::Action::Click);
        Some(frame.wrap(node, indicator).into_any_element())
    }

    fn toggle_resource_guard_popover(&mut self, cx: &mut Context<Self>) {
        self.resource_guard.open = !self.resource_guard.open;
        cx.notify();
    }

    pub(crate) fn handle_resource_guard_action(
        &mut self,
        action: &SemanticAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(id) = self.semantics.context.frame().id_for(KEY) else {
            return false;
        };
        if action.target != id {
            return false;
        }
        if matches!(action.kind, SemanticActionKind::Click) && self.resource_guard.shown().is_some()
        {
            self.toggle_resource_guard_popover(cx);
        }
        true
    }

    /// Each resource and the latest log lines, under the indicator.
    pub(crate) fn render_resource_guard_popover(
        &self,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !self.resource_guard.open {
            return None;
        }
        let status = self.resource_guard.shown()?;
        let anchor = self.resource_guard.anchor.clone();
        let bounds = anchor.get()?;
        let viewport = window.viewport_size();
        let width = 340_f32.min(f32::from(viewport.width) - 8.);
        let x = bounds
            .left()
            .clamp(px(4.), (viewport.width - px(width + 4.)).max(px(4.)));
        let mut popover = div()
            .id("resource-guard-popover")
            .absolute()
            .occlude()
            .left(x)
            .top(bounds.bottom() + px(4.))
            .w(px(width))
            .max_h(viewport.height - bounds.bottom() - px(12.))
            .overflow_y_scroll()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .rounded(px(6.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.panel)
            .shadow_lg()
            .text_size(px(11.))
            .line_height(px(15.))
            .on_mouse_down_out(
                cx.listener(move |root, event: &gpui::MouseDownEvent, _, cx| {
                    // The indicator's own click toggles it.
                    if !anchor
                        .get()
                        .is_some_and(|bounds| bounds.contains(&event.position))
                    {
                        root.resource_guard.open = false;
                        cx.notify();
                    }
                }),
            );
        for resource in &status.resources {
            popover = popover.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(dot(level_color(resource.level, palette)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(resource.label.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(palette.muted)
                            .child(format!(
                                "{}% · {}",
                                model::used_percent(resource),
                                capacity(resource)
                            )),
                    ),
            );
        }
        let log = recent_log(&status.log, &chrono::Local);
        if !log.is_empty() {
            popover = popover.child(div().my(px(4.)).h(px(1.)).bg(palette.border));
        }
        for (time, text) in log {
            popover = popover.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().flex_shrink_0().text_color(palette.muted).child(time))
                    .child(div().min_w_0().child(text)),
            );
        }
        Some(popover.into_any_element())
    }

    /// A marker on a tab whose guard message waits for the user's draft.
    pub(crate) fn resource_guard_held_marker(
        &self,
        tab: TabId,
        palette: Palette,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let text = self.resource_guard.held(tab)?;
        Some(
            dot(palette.status_color(WARN))
                .id(gpui::SharedString::from(format!("held-{tab}")))
                .size(px(6.))
                .tooltip(tooltip(format!("Held: {text}"), palette)),
        )
    }

    /// One line above the selected terminal while its message is held.
    pub(crate) fn resource_guard_banner(&self, palette: Palette) -> Option<AnyElement> {
        let tab = self.selected_tab()?;
        let text = self.resource_guard.held(tab)?;
        let line = format!("Held until you send or clear your draft: {text}");
        Some(
            div()
                .id("resource-guard-held")
                .h(px(22.))
                .flex_shrink_0()
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .bg(palette.panel)
                .border_b_1()
                .border_color(palette.border)
                .text_size(px(11.))
                .child(dot(palette.status_color(WARN)))
                .child(div().min_w_0().truncate().child(line.clone()))
                .tooltip(tooltip(line, palette))
                .into_any_element(),
        )
    }

    pub(crate) fn resource_guard_held_label(&self, tab: TabId) -> Option<String> {
        self.resource_guard
            .held(tab)
            .map(|text| format!("Held message: {text}"))
    }
}
