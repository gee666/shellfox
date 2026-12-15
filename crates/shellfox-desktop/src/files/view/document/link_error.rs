use super::super::{Control, control, text_button};
use crate::{accessibility::Role, files::Files, root::Root, theme::Palette};
use gpui::{AnyElement, Context, div, prelude::*, px};

const MISSING: &str = "File not found.";
const SEVERAL: &str = "Several files match.";

/// A terminal link that named nothing, or several files: the message, the matches to
/// pick from, the searched path with a copy button, and Retry. Centred when no document
/// is open, else a strip above it.
pub(super) fn render(
    root: &Root,
    files: &Files,
    centred: bool,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<AnyElement> {
    let link = files.link_error.as_ref()?;
    let (message, color) = if link.choices.is_empty() {
        (MISSING, palette.status_color(0xf87171))
    } else {
        (SEVERAL, palette.foreground)
    };
    Some(
        div()
            .p(px(8.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .when(centred, |view| view.flex_1().min_h_0().justify_center())
            .when(!centred, |view| {
                view.flex_shrink_0()
                    .border_b_1()
                    .border_color(palette.border)
            })
            .child(root.semantic_region(
                "files/link-error",
                Role::Label,
                message,
                div().text_color(color).child(message),
            ))
            .children(choices(root, &link.choices, palette, cx))
            .child(
                div()
                    .max_w_full()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(
                        div()
                            .min_w_0()
                            .font_family("Cascadia Code")
                            .text_size(px(11.))
                            .child(link.path.clone()),
                    )
                    .child(
                        Control::CopySearchedPath.wrap(
                            root,
                            "Copy searched path",
                            true,
                            None,
                            control("copy-searched-path", "copy", palette)
                                .tooltip(crate::assets::tooltip("Copy searched path", palette))
                                .on_click(
                                    cx.listener(|root, _, _, cx| root.copy_link_error_path(cx)),
                                ),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        text_button("retry-file-link", "Retry file", palette)
                            .on_click(cx.listener(|root, _, _, cx| root.retry_file_link(cx))),
                    )
                    .when(!centred, |actions| {
                        actions.child(
                            text_button("dismiss-link-error", "×", palette)
                                .w(px(24.))
                                .tooltip(crate::assets::tooltip("Dismiss", palette))
                                .on_click(cx.listener(|root, _, _, cx| {
                                    if let Some(files) = &mut root.files.panel {
                                        files.link_error = None;
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .into_any_element(),
    )
}

/// One row per match, named from where the matches part ways.
fn choices(
    root: &Root,
    paths: &[String],
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<AnyElement> {
    if paths.is_empty() {
        return None;
    }
    let shared = shared_folder(paths);
    let rows = paths.iter().map(|path| {
        let label = path[shared..].to_owned();
        let target = path.clone();
        root.semantic_region(
            &format!("files/link-choice/{path}"),
            Role::Button,
            label.clone(),
            div()
                .id(gpui::SharedString::from(format!("link-choice-{path}")))
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(palette.hover))
                .focus(|style| style.border_color(palette.accent))
                .border_1()
                .border_color(gpui::transparent_black())
                .rounded(px(2.))
                .px(px(4.))
                .py(px(1.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family("Cascadia Code")
                .text_size(px(11.))
                .tooltip(crate::assets::tooltip(path.clone(), palette))
                .on_click(
                    cx.listener(move |root, _, _, cx| root.open_link_choice(target.clone(), cx)),
                )
                .child(label),
        )
    });
    Some(
        div()
            .max_w_full()
            .flex()
            .flex_col()
            .items_start()
            .children(rows)
            .into_any_element(),
    )
}

/// Byte length of the folder every path starts with, so rows show only what differs.
fn shared_folder(paths: &[String]) -> usize {
    let [first, rest @ ..] = paths else {
        return 0;
    };
    if rest.is_empty() {
        return 0;
    }
    let mut shared = first.len();
    for path in rest {
        shared = first
            .bytes()
            .zip(path.bytes())
            .take(shared)
            .take_while(|(a, b)| a == b)
            .count();
    }
    // A separator is ASCII, so the byte after it starts a character in every path.
    first.as_bytes()[..shared]
        .iter()
        .rposition(|byte| matches!(byte, b'/' | b'\\'))
        .map_or(0, |end| end + 1)
}

#[cfg(test)]
mod tests {
    use super::shared_folder;

    #[test]
    fn choices_are_named_from_the_first_folder_that_differs() {
        let paths = ["/p/run1/out/a.wav", "/p/run2/out/a.wav"].map(String::from);
        assert_eq!(&paths[0][shared_folder(&paths)..], "run1/out/a.wav");
        let windows = [r"C:\p\x\a.wav", r"C:\p\xy\a.wav"].map(String::from);
        assert_eq!(&windows[1][shared_folder(&windows)..], r"xy\a.wav");
        assert_eq!(shared_folder(&["/p/a.wav".to_owned()]), 0);
    }
}
