use super::text_button_enabled;
use crate::{files::scrollbar::Scrollbar, theme::Palette};
use gpui::{
    AnyElement, App, Pixels, RenderImage, ScrollHandle, Size, StyledImage, Window, canvas, div,
    img, point, prelude::*, px, size,
};
use std::sync::Arc;

const STEPS: &[u16] = &[25, 50, 75, 100, 150, 200, 300, 400, 600, 800];
const FIT: usize = 3;

struct Viewer {
    step: usize,
    scroll: ScrollHandle,
    vertical: Scrollbar,
    horizontal: Scrollbar,
}

fn fitted(image: Size<f32>, viewport: Size<Pixels>) -> Size<Pixels> {
    let ratio = (f32::from(viewport.width) / image.width)
        .min(f32::from(viewport.height) / image.height)
        .min(1.);
    size(px(image.width * ratio), px(image.height * ratio))
}

// Preserve the point under the viewport center, including when one axis fits.
fn offset(view: Pixels, fit: Pixels, old: f32, new: f32, current: Pixels) -> Pixels {
    let before = (fit * old - view).max(px(0.));
    let after = (fit * new - view).max(px(0.));
    ((current + before / 2.) * (new / old) - after / 2.).clamp(-after, px(0.))
}

pub(in crate::files) fn render(
    image: &Arc<RenderImage>,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state(("image-view", image.id.0), cx, |_, _| Viewer {
        step: FIT,
        scroll: ScrollHandle::new(),
        vertical: Scrollbar::default(),
        horizontal: Scrollbar::default(),
    });
    let viewer = state.read(cx);
    let step = viewer.step;
    let viewport = viewer.scroll.bounds().size;
    let pixels = image.size(0);
    let fit = fitted(
        size(pixels.width.0 as f32, pixels.height.0 as f32),
        viewport,
    );
    let scale = |index: usize| f32::from(STEPS[index]) / 100.;
    let zoom = scale(step);
    let display = size(fit.width * zoom, fit.height * zoom);
    let mut controls = div()
        .flex()
        .justify_center()
        .gap(px(3.))
        .py(px(3.))
        .flex_shrink_0();
    for (id, label, hint, next) in [
        ("zoom-out", "−", "Zoom out", step.saturating_sub(1)),
        ("zoom-fit", "", "Fit image", FIT),
        ("zoom-in", "+", "Zoom in", (step + 1).min(STEPS.len() - 1)),
    ] {
        let handle = state.clone();
        controls = controls.child(
            text_button_enabled(id, label, palette, next != step)
                .min_w(px(28.))
                .when(next == FIT && label.is_empty(), |button| {
                    button.child(format!("{}%", STEPS[step]))
                })
                .tooltip(crate::assets::tooltip(hint, palette))
                .on_click(move |_, _, cx| {
                    handle.update(cx, |viewer, cx| {
                        let current = viewer.scroll.offset();
                        viewer.scroll.set_offset(point(
                            offset(viewport.width, fit.width, zoom, scale(next), current.x),
                            offset(viewport.height, fit.height, zoom, scale(next), current.y),
                        ));
                        viewer.step = next;
                        cx.notify();
                    });
                }),
        );
    }
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("image-scroll")
                        .size_full()
                        .overflow_scroll()
                        .track_scroll(&viewer.scroll)
                        .child(
                            div()
                                .w(display.width)
                                .h(display.height)
                                .min_w_full()
                                .min_h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    img(image.clone())
                                        .id("file-image")
                                        .w(display.width)
                                        .h(display.height)
                                        .with_fallback(crate::files::text_preview::image_error),
                                ),
                        ),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            if viewport != bounds.size {
                                window.request_animation_frame();
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(viewer.vertical.render(&viewer.scroll, palette))
                .child(viewer.horizontal.horizontal(&viewer.scroll, palette)),
        )
        .child(controls)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_preserves_aspect_ratio_and_never_stretches_small_images() {
        let view = size(px(400.), px(300.));
        assert_eq!(fitted(size(800., 400.), view), size(px(400.), px(200.)));
        assert_eq!(fitted(size(400., 800.), view), size(px(150.), px(300.)));
        assert_eq!(fitted(size(32., 16.), view), size(px(32.), px(16.)));
    }

    #[test]
    fn zoom_centers_then_preserves_pan_and_resets_at_fit() {
        assert_eq!(STEPS[FIT], 100);
        let x = |old, new, pan| offset(px(400.), px(400.), old, new, px(pan));
        assert_eq!(x(1., 2., 0.), px(-200.));
        assert_eq!(x(2., 4., -100.), px(-400.));
        assert_eq!(x(4., 2., -1200.), px(-400.));
        assert_eq!(x(4., 1., -800.), px(0.));
        assert_eq!(x(1., 0.5, 0.), px(0.));
    }
}
