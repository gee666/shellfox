//! The peer tab strip: one level of the session's tree, the way back up, and
//! the tools. Right-click on a tab opens the same menu as a tree node.
use super::*;
use crate::{
    chrome::button,
    subtabs::{self, MenuItem, TabMenu, TreeModel},
};
use session_dialog::Editor;

const PEER_MENU: [MenuItem; 3] = [MenuItem::NewSubtab, MenuItem::Rename, MenuItem::Close];
/// A host that predates subtabs offers no subtab item.
const FLAT_MENU: [MenuItem; 2] = [MenuItem::Rename, MenuItem::Close];

impl Root {
    pub(super) fn peer_tab_strip(
        &self,
        model: &TreeModel,
        files_available: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let subtabs_on = self.peer_subtabs_supported();
        let level = model.level();
        let mut strip = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(30.))
            .gap(px(3.))
            .px(px(4.))
            .border_b_1()
            .border_color(palette.border);
        if let Some(root) = level.to_top {
            let name = format!("Back to {}", model.title(root));
            let source = model.source.clone();
            let button = subtabs::to_top_button("peer-to-top", &name, palette)
                .tab_index(0)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.select_source_tab(&source, root, window, cx)
                }));
            strip = strip.child(self.workspace_button("workspace/peer/to-top", name, button));
        }
        if let Some(parent) = level.up {
            let name = format!("Up to {}", model.title(parent));
            let source = model.source.clone();
            let button = subtabs::up_button("peer-up", &name, palette)
                .tab_index(0)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.select_source_tab(&source, parent, window, cx)
                }));
            strip = strip.child(self.workspace_button("workspace/peer/up", name, button));
        }
        if level.to_top.is_some() {
            strip = strip.child(subtabs::nav_divider(palette));
        }
        let items = if subtabs_on {
            PEER_MENU.as_slice()
        } else {
            FLAT_MENU.as_slice()
        };
        for &id in &level.tabs {
            strip = strip.child(self.peer_tab_button(model, id, items, palette, cx));
        }
        let parent = level.parent;
        strip = strip
            .child(button("peer-add-tab", "+", palette).on_click(
                cx.listener(move |root, _, window, cx| root.add_peer_tab(parent, window, cx)),
            ))
            .child(div().flex_1());
        if subtabs_on {
            let has_subtabs = model
                .root()
                .is_some_and(|root| model.tree.descendant_count(root) > 0);
            let toggle = subtabs::tree_button(
                "peer-tabs-tree",
                self.subtab_panel_shown(),
                has_subtabs,
                palette,
            )
            .tab_index(0)
            .on_click(cx.listener(|root, _, window, cx| root.toggle_subtab_panel(window, cx)));
            strip = strip.child(self.workspace_button("workspace/peer/tree", "Tabs tree", toggle));
        }
        if files_available {
            strip = strip.child(self.peer_strip_tools(model, palette, cx));
        }
        strip.into_any_element()
    }

    fn peer_tab_button(
        &self,
        model: &TreeModel,
        id: TabId,
        items: &'static [MenuItem],
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(Dialog::PeerSession(dialog)) = &self.dialogs.current
            && let Editor::RenameTab(tab, field) = &dialog.editor
            && *tab == id
        {
            return self.tab_title_editor(field.clone(), cx);
        }
        let (select, enter, menu) = (
            model.source.clone(),
            model.source.clone(),
            model.source.clone(),
        );
        button(
            gpui::SharedString::from(format!("peer-tab-{id}")),
            model.title(id),
            palette,
        )
        .gap(px(4.))
        .when(model.selected == Some(id), |tab| {
            tab.text_color(palette.foreground).bg(palette.panel)
        })
        .children(model.badge(id).map(|badge| {
            subtabs::badge(id, badge, palette).on_click(cx.listener(move |root, _, window, cx| {
                cx.stop_propagation();
                root.enter_subtabs(&enter, id, window, cx);
            }))
        }))
        .on_click(
            cx.listener(move |root, _, window, cx| root.select_source_tab(&select, id, window, cx)),
        )
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |root, event: &gpui::MouseDownEvent, window, cx| {
                let menu = TabMenu::new(menu.clone(), id, items.to_vec(), event.position);
                root.open_tab_menu(menu, window, cx);
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }

    /// Screen reader clicks on the peer strip's level controls.
    pub(super) fn handle_peer_strip_action(
        &mut self,
        target: crate::accessibility::SemanticId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_local_source() {
            return false;
        }
        let Some(model) = self.peer_strip_model() else {
            return false;
        };
        let frame = self.semantics.context.frame();
        let matches = |key: &str| frame.id_for(key).ok() == Some(target);
        let level = model.level();
        let destination = if matches("workspace/peer/to-top") {
            level.to_top
        } else if matches("workspace/peer/up") {
            level.up
        } else {
            if matches("workspace/peer/tree") && self.peer_subtabs_supported() {
                self.toggle_subtab_panel(window, cx);
                return true;
            }
            return false;
        };
        if let Some(id) = destination {
            self.select_source_tab(&model.source, id, window, cx);
        }
        destination.is_some()
    }
}
