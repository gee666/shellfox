//! One file or folder row.
use super::{
    TreeView,
    actions::{activate, enter_key, row_key, row_semantics},
};
use crate::{
    assets::icon_sized,
    files::tree::rows::{ROW_HEIGHT, scroll_to, scroll_top},
    root::Root,
};
use gpui::{AnyElement, Context, KeyDownEvent, div, prelude::*, px};
use shellfox_files::{EntryKind, FileEntry};

impl TreeView<'_> {
    pub(super) fn entry_row(
        &self,
        index: usize,
        entry: &FileEntry,
        depth: usize,
        open: bool,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let files = self.files;
        let palette = self.palette;
        let kind = entry.kind;
        let directory = kind == EntryKind::Directory;
        let supported = kind != EntryKind::Other;
        let focus = supported.then(|| files.tree.focus_handle(&entry.path, cx));
        let row_focus = focus.clone();
        let selected = files.opened_path() == Some(entry.path.as_str());
        let path = entry.path.clone();
        let key_path = entry.path.clone();
        let scroll = files.tree.scroll.clone();
        let row = div()
            .id(gpui::SharedString::from(path.clone()))
            .group("file-entry")
            .h_full()
            .w_full()
            .flex()
            .items_center()
            .gap(px(5.))
            .pl(px(7.))
            .pr(px(10.))
            .text_size(px(12.))
            .children((0..depth.min(10)).map(|_| {
                div()
                    .w(px(10.))
                    .h_full()
                    .flex_shrink_0()
                    .pl(px(5.))
                    .child(div().w(px(1.)).h_full().bg(palette.border))
            }))
            .when(selected, |style| {
                style
                    .bg(palette.accent.opacity(0.14))
                    .text_color(palette.accent)
            })
            .when(!supported, |style| style.opacity(0.4))
            .child(
                div()
                    .w(px(11.))
                    .flex_shrink_0()
                    .text_color(palette.muted)
                    .when(directory, |slot| {
                        slot.child(icon_sized(if open { "down" } else { "chevron" }, 11.))
                    }),
            )
            .child(
                icon_sized(entry_icon(kind, &entry.name), 15.)
                    .flex_shrink_0()
                    .text_color(if directory {
                        palette.status_color(0xe2b568)
                    } else if selected {
                        palette.accent
                    } else {
                        palette.muted
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(crate::files::names::visible(&entry.name).into_owned()),
            )
            .when(directory, |row| {
                let path = entry.path.clone();
                let button = super::super::icon_button(
                    format!("enter:{path}"),
                    "enter-folder",
                    palette,
                    !files.busy(),
                )
                .tab_stop(false)
                .opacity(0.42)
                .group_hover("file-entry", |style| style.opacity(1.))
                .tooltip(crate::assets::tooltip("Enter folder (Alt+Right)", palette))
                .on_click(cx.listener(move |root, _, _, cx| {
                    cx.stop_propagation();
                    root.list_files(path.clone(), cx);
                }));
                row.child(row_semantics(
                    &self.frame,
                    &enter_key(&entry.path),
                    format!("Enter folder {}", entry.name),
                    !files.busy(),
                    false,
                    None,
                    button,
                ))
            })
            .when_some(focus, |row, focus| {
                row.track_focus(&focus.clone().tab_stop(true))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(files.tree.keyboard_focus, |row| {
                        row.focus(|style| style.border_color(palette.accent))
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(palette.hover))
                    .when(!files.tree.keyboard_focus, |row| {
                        row.tooltip(crate::assets::tooltip(entry.path.clone(), palette))
                    })
                    .on_click(cx.listener(move |root, _, window, cx| {
                        window.focus(&focus);
                        if !directory
                            && root
                                .files
                                .panel
                                .as_ref()
                                .is_some_and(|files| !files.has_document())
                        {
                            // Opening the first file shrinks the tree, so keep its row in view.
                            let top = index.saturating_sub(2) as f32 * ROW_HEIGHT;
                            if top > scroll_top(&scroll) {
                                scroll_to(&scroll, top);
                            }
                        }
                        activate(root, kind, path.clone(), cx);
                    }))
                    .on_key_down(cx.listener(move |root, event: &KeyDownEvent, window, cx| {
                        if directory
                            && event.keystroke.modifiers.alt
                            && event.keystroke.key == "right"
                        {
                            window.prevent_default();
                            cx.stop_propagation();
                            root.list_files(key_path.clone(), cx);
                            return;
                        }
                        if match event.keystroke.key.as_str() {
                            "left" => kind == EntryKind::Directory && open,
                            "right" => kind == EntryKind::Directory && !open,
                            _ => false,
                        } {
                            window.prevent_default();
                            cx.stop_propagation();
                            activate(root, kind, key_path.clone(), cx);
                        }
                    }))
            });
        row_semantics(
            &self.frame,
            &row_key(&entry.path),
            entry.name.clone(),
            supported,
            selected,
            row_focus,
            row,
        )
    }
}

fn entry_icon(kind: EntryKind, name: &str) -> &'static str {
    match kind {
        EntryKind::Directory => "folder",
        EntryKind::Symlink => "shortcut",
        _ => match name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .as_deref()
        {
            Some("png" | "jpg" | "jpeg" | "svg" | "webp" | "gif" | "bmp" | "avif" | "ico") => {
                "picture"
            }
            Some(
                "rs" | "go" | "py" | "cs" | "cpp" | "c" | "js" | "jsx" | "ts" | "tsx" | "json"
                | "html" | "css" | "sh" | "ps1",
            ) => "code",
            _ => "document",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_kind_takes_priority_over_extension() {
        assert_eq!(entry_icon(EntryKind::Directory, "demo.ts"), "folder");
        assert_eq!(entry_icon(EntryKind::Symlink, "test.png"), "shortcut");
        assert_eq!(entry_icon(EntryKind::File, "photo.JPG"), "picture");
    }
}
