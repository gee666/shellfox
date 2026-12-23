//! The list of matching folders under the Files location.
use crate::{files::Files, root::Root, theme::Palette};
use gpui::{Context, Window, div, prelude::*, px};

pub(crate) fn completion_key(value: &str) -> String {
    format!("files/completion/{value}")
}

pub(crate) fn completion_list(
    root: &Root,
    matches: &[String],
    files: &Files,
    palette: Palette,
    window: &Window,
    cx: &mut Context<Root>,
) -> impl IntoElement {
    use crate::accessibility::{Role, SemanticNode};
    let frame = root.semantics.context.frame();
    let active = files.completion.state.active();
    let max_height = (f32::from(window.viewport_size().height) * 0.35).min(240.);
    div()
        .id("file-directory-completions")
        .absolute()
        .top(px(35.))
        .left(px(4.))
        .right(px(4.))
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.prevent_default()
        })
        .track_scroll(&files.completion.scroll)
        .overflow_y_scroll()
        .max_h(px(max_height))
        .p(px(2.))
        .border_1()
        .border_color(palette.input_border)
        .rounded(px(2.))
        .bg(palette.input_bg)
        .font_family("Cascadia Code")
        .text_size(px(12.))
        .line_height(px(20.))
        .children(matches.iter().enumerate().map(|(index, value)| {
            let row = div()
                .id(("file-match", index))
                .flex()
                .items_center()
                .h(px(26.))
                .gap(px(6.))
                .px(px(6.))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(Some(index) == active, |style| {
                    style
                        .bg(palette.accent.opacity(0.12))
                        .border_color(palette.accent)
                })
                .hover(|style| style.bg(palette.hover))
                .cursor_pointer()
                .child(
                    crate::assets::icon("folder")
                        .size(px(16.))
                        .flex_shrink_0()
                        .text_color(palette.muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(crate::assets::path_ellipsis(value.clone(), 20.)),
                )
                .on_click(cx.listener(move |root, _, window, cx| {
                    root.choose_file_completion(index, window, cx)
                }));
            match (
                frame.id_for(&completion_key(value)),
                frame.id_for("root/files"),
            ) {
                (Ok(id), Ok(parent)) => {
                    let mut node = SemanticNode::new(id, Some(parent), Role::Button, value.clone());
                    node.data.set_selected(Some(index) == active);
                    node.data.add_action(crate::accessibility::Action::Click);
                    frame.wrap(node, row).into_any_element()
                }
                (Err(error), _) | (_, Err(error)) => {
                    frame.reject(error);
                    row.into_any_element()
                }
            }
        }))
}
