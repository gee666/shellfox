//! One row of the tree panel: connector cells, then the node box.
use super::{
    MenuItem, TabMenu, TreeModel,
    diagram::{self, Cell, Link, Row},
};
use crate::{
    accessibility::{Role, SemanticId, SemanticNode},
    assets::{icon_button_sized, tooltip},
    root::Root,
    sidebar::row::status_label,
    theme::Palette,
    workspace::tabs::activity::status_dot,
};
use gpui::{
    AnyElement, Context, Div, KeyDownEvent, MouseButton, Pixels, Point, SharedString, Window,
    canvas, div, prelude::*, px,
};
use shellfox_core::TabId;
use std::rc::Rc;

const ROW_HEIGHT: f32 = 26.;
/// Width of one connector column; lines run 6 px in, under the parent's box.
const INDENT: f32 = 14.;
const NODE_MENU: [MenuItem; 3] = [MenuItem::NewSubtab, MenuItem::Rename, MenuItem::Close];

pub(super) fn node_key(id: TabId) -> String {
    format!("workspace/subtabs/node/{id}")
}

impl Root {
    pub(super) fn subtab_node(
        &self,
        model: &Rc<TreeModel>,
        rows: &Rc<Vec<Row>>,
        row: &Row,
        tree_id: Option<SemanticId>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = row.id;
        let Some(node) = model.nodes.get(&id) else {
            return div().into_any_element();
        };
        let selected = model.selected == Some(id);
        // One node takes part in Tab order, the selection or else the root.
        let anchor = model
            .selected
            .filter(|tab| rows.iter().any(|row| row.id == *tab))
            .or_else(|| rows.first().map(|row| row.id));
        let focus = self.subtabs.node_focus(id, cx).tab_stop(anchor == Some(id));
        let can_add = self.tab_action_enabled(&model.source, id, MenuItem::NewSubtab);
        let bounds = self.subtabs.bounds.clone();
        let click_focus = focus.clone();
        let (click, menu, keys, add) = (model.clone(), model.clone(), model.clone(), model.clone());
        let rows_for_keys = rows.clone();
        let item = div()
            .id(SharedString::from(format!("subtab-node-{id}")))
            .group("subtab-node")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(22.))
            .pl(px(6.))
            .pr(px(2.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(if selected {
                palette.accent
            } else if row.on_path {
                palette.accent.opacity(0.45)
            } else {
                palette.border
            })
            .bg(if selected {
                palette.accent.opacity(0.12)
            } else {
                palette.sidebar
            })
            .text_size(px(12.))
            .text_color(if selected || row.on_path {
                palette.foreground
            } else {
                palette.muted
            })
            .cursor_pointer()
            .hover(|style| style.bg(palette.hover))
            .track_focus(&focus)
            .focus(|style| style.border_color(palette.accent).bg(palette.hover))
            .child(
                canvas(
                    move |area, _, _| {
                        bounds.borrow_mut().insert(id, area);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(status_dot(node.state, palette))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(node.title.clone()),
            )
            .when(row.descendants > 0, |item| {
                item.child(
                    div()
                        .flex_none()
                        .text_size(px(10.))
                        .text_color(palette.muted)
                        .child(row.descendants.to_string()),
                )
            })
            .when(can_add, |item| {
                item.child(
                    icon_button_sized(format!("subtab-add-{id}"), "plus", 18., 12., palette)
                        .opacity(0.)
                        .group_hover("subtab-node", |style| style.opacity(1.))
                        .tooltip(tooltip("New subtab", palette))
                        .on_click(cx.listener(move |root, _, window, cx| {
                            cx.stop_propagation();
                            let source = add.source.clone();
                            root.run_tab_action(source, id, MenuItem::NewSubtab, window, cx);
                        })),
                )
            })
            .on_click(cx.listener(move |root, _, window, cx| {
                click_focus.focus(window);
                root.select_source_tab(&click.source, id, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                    root.open_node_menu(&menu, id, event.position, false, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(move |root, event: &KeyDownEvent, window, cx| {
                root.subtab_node_key(&keys, &rows_for_keys, id, event, window, cx);
            }));
        let mut line = div()
            .flex()
            .flex_none()
            .w_full()
            .h(px(ROW_HEIGHT))
            .items_center();
        for cell in &row.cells {
            line = line.child(connector(*cell, palette));
        }
        let line = line.child(item);
        let frame = self.semantics.context.frame();
        let (Some(parent), Ok(node_id)) = (tree_id, frame.id_for(&node_key(id))) else {
            return line.into_any_element();
        };
        let mut semantic = SemanticNode::new(
            node_id,
            Some(parent),
            Role::TreeItem,
            node.title.to_string(),
        );
        semantic.data.set_level(row.cells.len() + 1);
        semantic.data.set_selected(selected);
        let mut description = status_label(node.state, None);
        if row.descendants > 0 {
            description = format!("{description}. {}", super::count_label(row.descendants));
            semantic.data.set_expanded(true);
        }
        semantic.data.set_description(description);
        semantic.data.set_keyboard_shortcut("Shift+F10");
        semantic.focus = Some(focus);
        frame.wrap(semantic, line).into_any_element()
    }

    fn open_node_menu(
        &mut self,
        model: &TreeModel,
        id: TabId,
        position: Point<Pixels>,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = TabMenu::new(model.source.clone(), id, NODE_MENU.to_vec(), position);
        let menu = if keyboard {
            menu.with_keyboard_focus()
        } else {
            menu
        };
        self.open_tab_menu(menu, window, cx);
    }

    fn subtab_node_key(
        &mut self,
        model: &TreeModel,
        rows: &[Row],
        id: TabId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform {
            return;
        }
        match key {
            "up" | "down" | "left" | "right" | "home" | "end" => {
                if let Some(target) = diagram::step(&model.tree, rows, id, key) {
                    self.subtabs.node_focus(target, cx).focus(window);
                    cx.notify();
                }
            }
            "enter" | "space" => self.select_source_tab(&model.source, id, window, cx),
            "menu" | "contextmenu" => self.open_node_menu_here(model, id, window, cx),
            "f10" if mods.shift => self.open_node_menu_here(model, id, window, cx),
            "escape" => self.focus_selected(window, cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn open_node_menu_here(
        &mut self,
        model: &TreeModel,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = self
            .subtabs
            .bounds
            .borrow()
            .get(&id)
            .map_or_else(Point::default, |bounds| {
                gpui::point(bounds.left(), bounds.bottom() + px(2.))
            });
        self.open_node_menu(model, id, position, true, window, cx);
    }
}

/// One connector column. Its lines meet the row above 2 px early, where the
/// node box above ends.
fn connector(cell: Cell, palette: Palette) -> Div {
    let color = |accent: bool| {
        if accent {
            palette.accent
        } else {
            palette.muted.opacity(0.35)
        }
    };
    let (upper, lower, arm) = match cell.link {
        Link::Blank => (false, false, false),
        Link::Pass => (true, true, false),
        Link::Tee => (true, true, true),
        Link::Elbow => (true, false, true),
    };
    let half = ROW_HEIGHT / 2.;
    let stroke = || div().absolute().left(px(6.));
    div()
        .relative()
        .flex_none()
        .w(px(INDENT))
        .h_full()
        .when(upper, |cell_box| {
            cell_box.child(
                stroke()
                    .top(px(-2.))
                    .h(px(half + 2.))
                    .w(px(1.))
                    .bg(color(cell.upper)),
            )
        })
        .when(lower, |cell_box| {
            cell_box.child(
                stroke()
                    .top(px(half))
                    .bottom_0()
                    .w(px(1.))
                    .bg(color(cell.lower)),
            )
        })
        .when(arm, |cell_box| {
            cell_box.child(
                stroke()
                    .top(px(half))
                    .w(px(INDENT - 6.))
                    .h(px(1.))
                    .bg(color(cell.arm)),
            )
        })
}
