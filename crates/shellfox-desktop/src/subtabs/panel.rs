//! The Tabs tree panel: the current top-level tab's tree as a diagram. It
//! shares the right side with Files and covers the terminal in narrow windows.
use super::{diagram, node::node_key};
use crate::{
    accessibility::{Role, SemanticAction, SemanticActionKind, SemanticNode},
    assets::icon_button_sized,
    root::Root,
    theme::Palette,
};
use gpui::{AnyElement, Context, Window, div, prelude::*, px};
use std::rc::Rc;

const PANEL_WIDTH: f32 = 220.;

impl Root {
    /// The tree panel, unless Files takes the right side or nothing is open.
    pub(crate) fn subtab_panel(
        &self,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.subtab_panel_shown() {
            return None;
        }
        let model = self.current_tree_model(cx)?;
        let root = model.root()?;
        self.subtabs.retain(&model.tree);
        let narrow = self.files_narrow(window);
        let title = model.title(root);
        let rows = Rc::new(diagram::rows(&model.tree, root, model.selected));
        let model = Rc::new(model);
        let frame = self.semantics.context.frame();
        let ids = (
            frame.id_for("workspace/subtabs"),
            frame.id_for("workspace/subtabs/tree"),
        );
        let (region_id, tree_id) = match ids {
            (Ok(region), Ok(tree)) => (Some(region), Some(tree)),
            (region, tree) => {
                for error in [region.err(), tree.err()].into_iter().flatten() {
                    frame.reject(error);
                }
                (None, None)
            }
        };
        let mut body = div()
            .id("subtab-tree")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(8.))
            .py(px(6.))
            .flex()
            .flex_col();
        for row in rows.iter() {
            body = body.child(self.subtab_node(&model, &rows, row, tree_id, palette, cx));
        }
        let body = match (region_id, tree_id) {
            (Some(region), Some(tree)) => frame
                .wrap(
                    SemanticNode::new(tree, Some(region), Role::Tree, title.to_string()),
                    body,
                )
                .into_any_element(),
            _ => body.into_any_element(),
        };
        let close = icon_button_sized("subtabs-close", "close", 24., 12., palette)
            .tab_index(0)
            .focus(|style| style.border_1().border_color(palette.accent))
            .on_click(cx.listener(|root, _, window, cx| root.toggle_subtab_panel(window, cx)));
        let header = div()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(3.))
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(palette.foreground)
                    .child(title),
            )
            .child(self.workspace_button("workspace/subtabs/close", "Close tabs tree", close));
        let panel = div()
            .id("subtab-panel")
            .occlude()
            .flex_none()
            .h_full()
            .when(narrow, |panel| panel.w_full())
            .when(!narrow, |panel| {
                panel
                    .w(px(PANEL_WIDTH))
                    .border_l_1()
                    .border_color(palette.border)
            })
            .flex()
            .flex_col()
            .bg(palette.panel)
            .child(header)
            .child(body);
        Some(self.semantic_region("workspace/subtabs", Role::Pane, "Tabs tree", panel))
    }

    pub(crate) fn handle_subtab_semantic_action(
        &mut self,
        action: &SemanticAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            action.kind,
            SemanticActionKind::Click | SemanticActionKind::Focus
        ) || !self.subtab_panel_shown()
            || self.dialogs.current.is_some()
            || self.tabs.menu.is_some()
        {
            return false;
        }
        let frame = self.semantics.context.frame();
        let clicked = matches!(action.kind, SemanticActionKind::Click);
        if frame.id_for("workspace/subtabs/close").ok() == Some(action.target) {
            if clicked {
                self.toggle_subtab_panel(window, cx);
            }
            return clicked;
        }
        let Some(model) = self.current_tree_model(cx) else {
            return false;
        };
        let Some(id) = model
            .tree
            .tabs()
            .iter()
            .copied()
            .find(|id| frame.id_for(&node_key(*id)).ok() == Some(action.target))
        else {
            return false;
        };
        self.subtabs.node_focus(id, cx).focus(window);
        if clicked {
            self.select_source_tab(&model.source, id, window, cx);
        }
        cx.notify();
        true
    }
}
