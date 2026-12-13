use super::{Control, browser::new_file, control, icon_button};
use crate::{
    files::{Files, pending::FileAction},
    root::Root,
    theme::Palette,
};
use gpui::{Context, div, prelude::*, px};

impl Root {
    pub(super) fn files_header(
        &self,
        files: &Files,
        palette: Palette,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let busy = files.busy();
        let mut header = div()
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .bg(palette.sidebar)
            .border_b_1()
            .border_color(palette.border)
            .when(files.has_document(), |bar| {
                bar.child(
                    Control::Browser.wrap(
                        self,
                        "Toggle file browser",
                        true,
                        Some(&files.browser_focus.toggle),
                        control(
                            if files.browser {
                                "collapse-file-browser"
                            } else {
                                "expand-file-browser"
                            },
                            if files.browser { "up" } else { "down" },
                            palette,
                        )
                        .track_focus(&files.browser_focus.toggle)
                        .bg(if files.browser {
                            palette.hover
                        } else {
                            palette.surface
                        })
                        .border_color(palette.border)
                        .when(files.browser, |style| style.text_color(palette.accent))
                        .tooltip(crate::assets::tooltip(
                            format!(
                                "{} file browser ({})",
                                if files.browser { "Collapse" } else { "Expand" },
                                if cfg!(target_os = "macos") {
                                    "⌘⇧E"
                                } else {
                                    "Ctrl+Shift+E"
                                },
                            ),
                            palette,
                        ))
                        .on_click(
                            cx.listener(|root, _, window, cx| root.toggle_file_browser(window, cx)),
                        ),
                    ),
                )
            })
            .child(
                div()
                    .px(px(4.))
                    .flex_shrink_0()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Files"),
            )
            .when(!files.browser, |bar| bar.child(div().flex_1()))
            .when(files.browser, |bar| {
                bar.child(filter(files, palette, cx))
                    .child(
                        icon_button("refresh-files", "reload", palette, !busy)
                            .tooltip(crate::assets::tooltip("Refresh files", palette))
                            .when(!busy, |button| {
                                button.on_click(cx.listener(|root, _, _, cx| {
                                    if let Some(path) =
                                        root.files.panel.as_ref().and_then(|files| {
                                            files
                                                .listing_error
                                                .as_ref()
                                                .and_then(|error| error.retry.clone())
                                                .or_else(|| {
                                                    files
                                                        .listing
                                                        .as_ref()
                                                        .map(|listing| listing.path.clone())
                                                })
                                        })
                                    {
                                        root.list_files(path, cx);
                                    }
                                }))
                            }),
                    )
                    .child(new_file::button(self, files, palette, cx))
            })
            .when(files.backend.is_local(), |header| {
                header.child(
                    control("open-folder-explorer", "folder", palette)
                        .tooltip(crate::assets::tooltip("Open in system explorer", palette))
                        .on_click(cx.listener(|root, _, _, cx| root.open_file_explorer(false, cx))),
                )
            });
        if !narrow || files.maximized {
            header = header.child(
                Control::Maximize.wrap(
                    self,
                    if files.maximized {
                        "Restore file"
                    } else {
                        "Maximize file"
                    },
                    true,
                    None,
                    control(
                        if files.maximized {
                            "restore-file"
                        } else {
                            "maximize-file"
                        },
                        if files.maximized {
                            "restore"
                        } else {
                            "maximize"
                        },
                        palette,
                    )
                    .when(files.maximized, |style| {
                        style.bg(palette.hover).text_color(palette.accent)
                    })
                    .tooltip(crate::assets::tooltip(
                        if files.maximized {
                            "Restore file"
                        } else {
                            "Maximize file"
                        },
                        palette,
                    ))
                    .on_click(
                        cx.listener(|root, _, window, cx| root.toggle_file_maximized(window, cx)),
                    ),
                ),
            );
        }
        header =
            header.child(
                Control::Close.wrap(
                    self,
                    "Close file sidebar",
                    true,
                    None,
                    control("hide-files", "close", palette)
                        .tooltip(crate::assets::tooltip("Close file sidebar", palette))
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.request_file_action(FileAction::Hide, cx)
                        })),
                ),
            );

        header
    }
}

fn filter(files: &Files, palette: Palette, cx: &mut Context<Root>) -> impl IntoElement {
    let field = files.filter.clone();
    let active = !field.read(cx).text.is_empty();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(2.))
        .child(div().flex_1().min_w_0().child(field.clone()))
        .when(active, |row| {
            row.child(
                control("clear-folder-filter", "close", palette)
                    .tooltip(crate::assets::tooltip("Clear filter (Esc)", palette))
                    .on_click(cx.listener(|root, _, window, cx| {
                        if let Some(files) = &root.files.panel {
                            files
                                .filter
                                .update(cx, |field, cx| field.set_text(String::new(), cx));
                            files.filter.read(cx).focus(window);
                        }
                    })),
            )
        })
        .capture_key_down(
            cx.listener(move |root, event: &gpui::KeyDownEvent, window, cx| {
                if !field.read(cx).is_focused(window) || field.read(cx).is_composing() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => field.update(cx, |field, cx| field.set_text(String::new(), cx)),
                    "down" | "enter" => {
                        let Some(files) = &mut root.files.panel else {
                            return;
                        };
                        if let Some((index, focus)) = files.tree.first_row.borrow().as_ref() {
                            files.tree.keyboard_focus = true;
                            window.focus(focus);
                            files.tree.scroll.scroll_to_item(*index);
                            cx.notify();
                        }
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }),
        )
}
