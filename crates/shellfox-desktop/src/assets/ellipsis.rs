//! One-line labels shortened with "…" to the width they really get.
use gpui::{SharedString, div, prelude::*, px};

pub(crate) fn ellipsis(text: impl Into<SharedString>, line_height: f32) -> impl gpui::IntoElement {
    let text = text.into();
    // A flex item can be measured at its intrinsic width before it shrinks.
    // Use the final bounds so the ellipsis always fits the actual column.
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let system = window.text_system();
            let mut runs = vec![style.to_run(text.len())];
            let shortened = system.line_wrapper(style.font(), font_size).truncate_line(
                text.clone(),
                bounds.size.width,
                "…",
                &mut runs,
            );
            let line = system.shape_line(shortened, font_size, &runs, None);
            let _ = line.paint(bounds.origin, px(line_height), window, cx);
        },
    )
    .w_full()
    .h(px(line_height))
}

/// Shortens a path at its start: its last folders say which one it is.
pub(crate) fn path_ellipsis(
    path: impl Into<SharedString>,
    line_height: f32,
) -> impl gpui::IntoElement {
    let path = path.into();
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let system = window.text_system().clone();
            let shape = |text: SharedString| {
                let runs = [style.to_run(text.len())];
                system.shape_line(text, font_size, &runs, None)
            };
            let mut line = shape(path.clone());
            if line.width > bounds.size.width {
                let room = bounds.size.width - shape("…".into()).width;
                let start = tail_start(&path, |index| line.width - line.x_for_index(index) <= room);
                line = shape(format!("…{}", &path[start..]).into());
            }
            let _ = line.paint(bounds.origin, px(line_height), window, cx);
        },
    )
    .w_full()
    .h(px(line_height))
}

/// Where the longest end of `text` that `fits` starts.
fn tail_start(text: &str, fits: impl Fn(usize) -> bool) -> usize {
    text.char_indices()
        .map(|(index, _)| index)
        .find(|index| fits(*index))
        .unwrap_or(text.len())
}

pub(crate) fn inline_ellipsis(
    text: impl Into<SharedString>,
    line_height: f32,
) -> impl gpui::IntoElement {
    let text = text.into();
    // Reserve the label's natural width so adjacent icons follow short labels.
    div()
        .relative()
        .h(px(line_height))
        .child(div().invisible().whitespace_nowrap().child(text.clone()))
        .child(
            div()
                .absolute()
                .inset_0()
                .child(ellipsis(text, line_height)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_path_keeps_the_end_that_fits() {
        let path = "~/Workshop/équipe/app";
        let tail = |columns: usize| {
            let start = tail_start(path, |index| path[index..].chars().count() <= columns);
            &path[start..]
        };
        assert_eq!(tail(5), "e/app");
        assert_eq!(tail(10), "équipe/app");
        assert_eq!(tail(99), path);
        assert_eq!(tail(0), "");
    }
}
