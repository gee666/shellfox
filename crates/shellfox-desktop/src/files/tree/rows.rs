//! The file tree as a flat run of equal-height rows, of which only those in view are drawn.
use super::Branch;
use crate::files::Files;
use gpui::{App, FocusHandle, ScrollHandle, SharedString, Window, point, px};
use shellfox_files::{EntryKind, FileEntry, FileList};
use std::{collections::HashMap, ops::Range};

pub(crate) const ROW_HEIGHT: f32 = 24.;
/// Rows drawn past each edge of the view, so a scroll step never shows a gap.
const OVERSCAN: usize = 8;

type Branches = HashMap<String, (u64, Branch)>;

pub(crate) enum TreeRow<'a> {
    Entry {
        entry: &'a FileEntry,
        depth: usize,
        open: bool,
    },
    Note(SharedString),
    Failed {
        path: &'a str,
        error: &'a str,
    },
}

impl TreeRow<'_> {
    /// The path of a row the keyboard can reach.
    fn target(&self) -> Option<&str> {
        match self {
            Self::Entry { entry, .. } if entry.kind != EntryKind::Other => Some(&entry.path),
            _ => None,
        }
    }
}

/// `query` is lowercase and filters the top level only.
fn flatten<'a>(listing: &'a FileList, branches: &'a Branches, query: &str) -> Vec<TreeRow<'a>> {
    let mut rows = Vec::with_capacity(listing.entries.len());
    push_listing(&mut rows, listing, branches, query, 0);
    rows
}

fn push_listing<'a>(
    rows: &mut Vec<TreeRow<'a>>,
    listing: &'a FileList,
    branches: &'a Branches,
    query: &str,
    depth: usize,
) {
    // First, because the end of a listing this long is never seen.
    if listing.truncated {
        rows.push(TreeRow::Note(
            format!(
                "Only {} entries are listed. Enter a path to open others.",
                listing.entries.len()
            )
            .into(),
        ));
    }
    let start = rows.len();
    for entry in &listing.entries {
        if !matches_filter(depth, &entry.name, query) {
            continue;
        }
        let branch = (entry.kind == EntryKind::Directory)
            .then(|| branches.get(&entry.path))
            .flatten()
            .map(|(_, branch)| branch);
        rows.push(TreeRow::Entry {
            entry,
            depth,
            open: branch.is_some(),
        });
        match branch {
            Some(Branch::Loading) => rows.push(TreeRow::Note("Loading folder…".into())),
            Some(Branch::Ready(children)) => {
                push_listing(rows, children, branches, query, depth + 1);
            }
            Some(Branch::Failed(error)) => rows.push(TreeRow::Failed {
                path: &entry.path,
                error,
            }),
            None => {}
        }
    }
    if rows.len() == start {
        rows.push(TreeRow::Note(
            if listing.entries.is_empty() {
                "Empty folder"
            } else {
                "No matches in this listing"
            }
            .into(),
        ));
    }
}

fn matches_filter(depth: usize, name: &str, query: &str) -> bool {
    depth > 0 || query.is_empty() || name.to_lowercase().contains(query)
}

/// The rows to draw. `viewport` may exceed the tree's own height, which is not known until
/// layout; the offset may lie past the end after the tree shrank.
pub(crate) fn rows_in_view(scroll_top: f32, viewport: f32, total: usize) -> Range<usize> {
    let count = (viewport / ROW_HEIGHT).ceil() as usize + 2 * OVERSCAN;
    let start = ((scroll_top / ROW_HEIGHT) as usize)
        .saturating_sub(OVERSCAN)
        .min(total.saturating_sub(count));
    start..(start + count).min(total)
}

/// Where a movement key goes from `current`, skipping rows that take no focus.
fn step(rows: &[TreeRow], current: usize, key: &str) -> Option<usize> {
    let reachable = |index: &usize| rows[*index].target().is_some();
    let next = match key {
        "down" => (current + 1..rows.len()).find(reachable),
        "up" => (0..current).rev().find(reachable),
        "home" => (0..rows.len()).find(reachable),
        "end" => (0..rows.len()).rev().find(reachable),
        _ => return None,
    };
    Some(next.unwrap_or(current))
}

pub(crate) fn scroll_top(scroll: &ScrollHandle) -> f32 {
    -f32::from(scroll.offset().y)
}

/// Layout clamps the offset to the tree's real extent.
pub(crate) fn scroll_to(scroll: &ScrollHandle, top: f32) {
    scroll.set_offset(point(scroll.offset().x, px(-top.max(0.))));
}

fn reveal(scroll: &ScrollHandle, index: usize) {
    let view = f32::from(scroll.bounds().size.height);
    let current = scroll_top(scroll);
    let top = index as f32 * ROW_HEIGHT;
    if top < current {
        scroll_to(scroll, top);
    } else if view > 0. && top + ROW_HEIGHT > current + view {
        scroll_to(scroll, top + ROW_HEIGHT - view);
    }
}

impl Files {
    pub(crate) fn tree_rows(&self, cx: &App) -> Vec<TreeRow<'_>> {
        let query = self.filter.read(cx).text.trim().to_lowercase();
        self.listing
            .as_ref()
            .filter(|_| !self.tree.loading)
            .map(|listing| flatten(listing, &self.tree.branches, &query))
            .unwrap_or_default()
    }

    /// The row holding keyboard focus, which stays drawn when scrolled away so that its
    /// keys still arrive.
    pub(crate) fn focused_row(&self, rows: &[TreeRow], window: &Window) -> Option<usize> {
        let focus = self.tree.focus.borrow();
        let (path, _) = focus.iter().find(|(_, focus)| focus.is_focused(window))?;
        rows.iter()
            .position(|row| row.target() == Some(path.as_str()))
    }

    pub(crate) fn move_tree_focus(&self, key: &str, window: &mut Window, cx: &App) -> bool {
        let rows = self.tree_rows(cx);
        self.focused_row(&rows, window)
            .and_then(|current| step(&rows, current, key))
            .is_some_and(|next| self.focus_row(&rows, next, window, cx))
    }

    pub(crate) fn focus_first_row(&self, window: &mut Window, cx: &App) -> bool {
        let rows = self.tree_rows(cx);
        step(&rows, 0, "home").is_some_and(|first| self.focus_row(&rows, first, window, cx))
    }

    fn focus_row(&self, rows: &[TreeRow], index: usize, window: &mut Window, cx: &App) -> bool {
        let Some(path) = rows.get(index).and_then(TreeRow::target) else {
            return false;
        };
        let focus: FocusHandle = self.tree.focus_handle(path, cx);
        window.focus(&focus);
        reveal(&self.tree.scroll, index);
        true
    }
}

#[cfg(test)]
mod tests;
