//! Draws the part of the file tree that is in view.
mod actions;
mod entry;
use crate::{
    accessibility::SemanticFrame,
    files::{
        Files,
        tree::rows::{ROW_HEIGHT, TreeRow, rows_in_view, scroll_top},
    },
    root::Root,
    theme::Palette,
};
use actions::{retry_key, row_semantics};
use gpui::{AnyElement, Context, KeyDownEvent, Window, div, prelude::*, px};

pub(super) struct TreeView<'a> {
    files: &'a Files,
    frame: SemanticFrame,
    palette: Palette,
}

impl<'a> TreeView<'a> {
    pub fn new(root: &Root, files: &'a Files, palette: Palette) -> Self {
        Self {
            files,
            frame: root.semantics.context.frame(),
            palette,
        }
    }

    pub fn render(&self, window: &Window, cx: &mut Context<Root>) -> AnyElement {
        let rows = self.files.tree_rows(cx);
        let scroll = &self.files.tree.scroll;
        let viewport = f32::from(window.viewport_size().height);
        let drawn = rows_in_view(scroll_top(scroll), viewport, rows.len());
        let focused = self
            .files
            .focused_row(&rows, window)
            .filter(|index| !drawn.contains(index));
        let elements: Vec<_> = drawn
            .chain(focused)
            .map(|index| {
                div()
                    .absolute()
                    .top(px(index as f32 * ROW_HEIGHT))
                    .left_0()
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .child(self.row(index, &rows[index], cx))
            })
            .collect();
        let tree =
            div()
                .id("file-tree")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(rows.len() as f32 * ROW_HEIGHT))
                        .children(elements),
                )
                .on_key_down(cx.listener(|root, event: &KeyDownEvent, window, cx| {
                    if root.files.panel.as_ref().is_some_and(|files| {
                        files.move_tree_focus(&event.keystroke.key, window, cx)
                    }) {
                        window.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                }));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(tree)
            .child(self.files.tree.scrollbar.render(scroll, self.palette))
            .into_any_element()
    }

    fn row(&self, index: usize, row: &TreeRow, cx: &mut Context<Root>) -> AnyElement {
        match row {
            TreeRow::Entry { entry, depth, open } => {
                self.entry_row(index, entry, *depth, *open, cx)
            }
            TreeRow::Note(text) => div()
                .h_full()
                .px(px(8.))
                .flex()
                .items_center()
                .text_color(self.palette.muted)
                .child(div().min_w_0().truncate().child(text.clone()))
                .into_any_element(),
            TreeRow::Failed { path, error } => self.failed_row(path, error, cx),
        }
    }

    fn failed_row(&self, path: &str, error: &str, cx: &mut Context<Root>) -> AnyElement {
        let key = retry_key(path);
        let path = path.to_owned();
        let row = div()
            .id(gpui::SharedString::from(key.clone()))
            .h_full()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_color(self.palette.muted)
            .tooltip(crate::assets::tooltip(error.to_owned(), self.palette))
            .child(div().min_w_0().truncate().child(error.to_owned()))
            .child(
                super::super::text_button("retry-branch", "Retry folder", self.palette)
                    .h(px(20.))
                    .flex_shrink_0()
                    .on_click(
                        cx.listener(move |root, _, _, cx| root.load_file_branch(path.clone(), cx)),
                    ),
            );
        row_semantics(
            &self.frame,
            &key,
            "Retry folder".to_owned(),
            true,
            false,
            None,
            row,
        )
    }
}

pub(super) fn message(text: impl Into<gpui::SharedString>, palette: Palette) -> gpui::Div {
    message_style(palette).child(text.into())
}

pub(super) fn retry_message(
    text: impl Into<gpui::SharedString>,
    palette: Palette,
    id: &'static str,
    on_retry: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    message_style(palette)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .child(div().max_w_full().child(text.into()))
        .child(super::super::text_button(id, "Retry folder", palette).on_click(on_retry))
}

fn message_style(palette: Palette) -> gpui::Div {
    div().px(px(8.)).py(px(5.)).text_color(palette.muted)
}
