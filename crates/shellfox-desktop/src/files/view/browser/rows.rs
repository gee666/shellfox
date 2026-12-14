mod actions;
use crate::{
    accessibility::SemanticFrame,
    assets::icon_sized,
    files::{
        Files,
        tree::{Branch, compare_entries},
    },
    root::Root,
    theme::Palette,
};
use actions::{activate, enter_key, retry_key, row_key, row_semantics};
use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, Window, div, prelude::*, px};
use shellfox_files::{EntryKind, FileList};

pub(super) struct Rows<'a> {
    files: &'a Files,
    frame: SemanticFrame,
    palette: Palette,
    elements: Vec<AnyElement>,
    keyboard: Vec<(usize, FocusHandle)>,
}

impl<'a> Rows<'a> {
    pub fn new(root: &Root, files: &'a Files, palette: Palette) -> Self {
        Self {
            files,
            frame: root.semantics.context.frame(),
            palette,
            elements: Vec::new(),
            keyboard: Vec::new(),
        }
    }

    pub fn listing(&mut self, listing: &FileList, depth: usize, cx: &mut Context<Root>) {
        if listing.entries.is_empty() {
            self.push(message("Empty folder", self.palette));
        }
        let query = self.files.filter.read(cx).text.trim().to_lowercase();
        let mut entries: Vec<_> = listing
            .entries
            .iter()
            .filter(|entry| matches_filter(depth, &entry.name, &query))
            .collect();
        if entries.is_empty() && !listing.entries.is_empty() {
            self.push(message("No matches in this listing", self.palette));
        }
        entries.sort_by(|a, b| compare_entries(a, b));
        for entry in entries {
            let kind = entry.kind;
            let branch = self
                .files
                .tree
                .branches
                .get(&entry.path)
                .map(|(_, branch)| branch);
            let supported = kind != EntryKind::Other;
            let mut focus = None;
            if supported {
                let handle = self
                    .files
                    .tree
                    .focus
                    .borrow_mut()
                    .entry(entry.path.clone())
                    .or_insert_with(|| cx.focus_handle())
                    .clone();
                focus = Some(handle.clone());
                self.keyboard.push((self.elements.len(), handle));
            }
            let selected = self.files.opened_path() == Some(entry.path.as_str());
            let path = entry.path.clone();
            let key_path = entry.path.clone();
            let open = branch.is_some();
            let palette = self.palette;
            let row_focus = focus.clone();
            let directory = kind == EntryKind::Directory;
            let index = self.elements.len();
            let scroll = self.files.tree.scroll.clone();
            let row = div()
                .id(gpui::SharedString::from(path.clone()))
                .group("file-entry")
                .h(px(24.))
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
                        !self.files.busy(),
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
                        !self.files.busy(),
                        false,
                        None,
                        button,
                    ))
                })
                .when_some(focus, |row, focus| {
                    row.track_focus(&focus.clone().tab_stop(true))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .when(self.files.tree.keyboard_focus, |row| {
                            row.focus(|style| style.border_color(palette.accent))
                        })
                        .cursor_pointer()
                        .hover(|style| style.bg(palette.hover))
                        .when(!self.files.tree.keyboard_focus, |row| {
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
                                // GPUI still measures against the full tree until the split is painted.
                                let first = scroll.top_item();
                                if index > first + 2 {
                                    scroll.scroll_to_top_of_item(index - 2);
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
            let row = row_semantics(
                &self.frame,
                &row_key(&entry.path),
                entry.name.clone(),
                supported,
                selected,
                row_focus,
                row,
            );
            self.push(row);
            match branch {
                Some(Branch::Loading) => self.push(message("Loading folder…", palette)),
                Some(Branch::Ready(children)) => self.listing(children, depth + 1, cx),
                Some(Branch::Failed(error)) => {
                    let path = entry.path.clone();
                    let retry = retry_message(
                        error.clone(),
                        palette,
                        "retry-branch",
                        cx.listener(move |root, _, _, cx| root.load_file_branch(path.clone(), cx)),
                    );
                    let retry = row_semantics(
                        &self.frame,
                        &retry_key(&entry.path),
                        "Retry folder".to_owned(),
                        true,
                        false,
                        None,
                        retry,
                    );
                    self.push(retry);
                }
                None => {}
            }
        }
        if listing.truncated {
            self.push(message(
                "Folder listing truncated. Open a subfolder or enter its path.",
                self.palette,
            ));
        }
    }

    pub fn push(&mut self, row: impl IntoElement) {
        self.elements.push(row.into_any_element());
    }

    pub fn render(self) -> AnyElement {
        self.files
            .tree
            .first_row
            .replace(self.keyboard.first().cloned());
        let scroll = self.files.tree.scroll.clone();
        let scrollbar = self.files.tree.scrollbar.render(&scroll, self.palette);
        let tree = div()
            .id("file-tree")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .children(self.elements)
            .on_key_down(move |event: &KeyDownEvent, window: &mut Window, cx| {
                let Some(current) = self
                    .keyboard
                    .iter()
                    .position(|(_, focus)| focus.is_focused(window))
                else {
                    return;
                };
                let next = match event.keystroke.key.as_str() {
                    "down" => (current + 1).min(self.keyboard.len() - 1),
                    "up" => current.saturating_sub(1),
                    "home" => 0,
                    "end" => self.keyboard.len() - 1,
                    _ => return,
                };
                let (row, focus) = &self.keyboard[next];
                window.focus(focus);
                scroll.scroll_to_item(*row);
                window.prevent_default();
                cx.stop_propagation();
            });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(tree)
            .child(scrollbar)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
fn matches_filter(depth: usize, name: &str, query: &str) -> bool {
    depth > 0 || query.is_empty() || name.to_lowercase().contains(query)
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
