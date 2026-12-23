//! Mouse selection drawn by the view itself. A terminal frame can take over 100 ms
//! to arrive, so a drag paints at once and the terminal gets only its result.
use super::{Backend, SharedScreen, TerminalView};
use gpui::{Context, Pixels, Point};
use shellfox_ghostty_vt::{
    PresentationSelection, PresentationSelectionKind, Selection, ViewportPoint,
};

/// Selected cells known to this view before a terminal frame shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalSelection {
    Empty,
    Range {
        start: ViewportPoint,
        end: ViewportPoint,
        rectangle: bool,
    },
}

impl LocalSelection {
    /// Word, line and select-all boundaries are only known to the terminal.
    fn of(selection: Option<Selection>) -> Option<Self> {
        match selection {
            None => Some(Self::Empty),
            Some(Selection::Range {
                start,
                end,
                rectangle,
            }) => Some(Self::Range {
                start,
                end,
                rectangle,
            }),
            Some(_) => None,
        }
    }

    /// Both ends are included, as in Ghostty.
    pub(crate) fn contains(self, x: u16, y: u16) -> bool {
        let Self::Range {
            start,
            end,
            rectangle,
        } = self
        else {
            return false;
        };
        if rectangle {
            (start.x.min(end.x)..=start.x.max(end.x)).contains(&x)
                && (start.y.min(end.y)..=start.y.max(end.y)).contains(&y)
        } else {
            let (a, b) = ((start.y, start.x), (end.y, end.x));
            (a.min(b)..=a.max(b)).contains(&(y, x))
        }
    }

    /// Whether a frame has this selection. Output may have scrolled it since, so
    /// only the distance between its rows counts.
    fn shown_by(self, frame: Option<PresentationSelection>) -> bool {
        match (self, frame) {
            (Self::Empty, None) => true,
            (
                Self::Range {
                    start,
                    end,
                    rectangle,
                },
                Some(shown),
            ) => {
                shown.kind == PresentationSelectionKind::Range
                    && shown.rectangle == rectangle
                    && (shown.anchor.x, shown.focus.x) == (start.x, end.x)
                    && i128::from(shown.focus.row) - i128::from(shown.anchor.row)
                        == i128::from(end.y) - i128::from(start.y)
            }
            _ => false,
        }
    }
}

/// The last selection sent to the host, until a frame shows it.
#[derive(Default)]
pub(super) struct SentSelection {
    selection: Option<LocalSelection>,
    /// Frames accepted since the host applied it; None before its reply.
    frames: Option<u8>,
}

impl SentSelection {
    pub fn send(&mut self, selection: Option<Selection>) {
        self.selection = LocalSelection::of(selection);
        self.frames = None;
    }

    pub fn applied(&mut self, selection: Option<Selection>) {
        if self.selection == LocalSelection::of(selection) {
            self.frames = Some(0);
        }
    }

    /// The first frame after the reply may predate the selection. The second
    /// can't, so it wins even if the terminal has changed the selection since.
    pub fn accept_frame(&mut self, shown: Option<PresentationSelection>) {
        let Some(sent) = self.selection else {
            return;
        };
        self.frames = self.frames.map(|frames| frames + 1);
        if sent.shown_by(shown) || self.frames >= Some(2) {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Default)]
pub(super) struct SelectionDrag {
    anchor: Option<ViewportPoint>,
    rectangle: bool,
    end: Option<ViewportPoint>,
}

impl SelectionDrag {
    pub fn begin(&mut self, anchor: ViewportPoint, rectangle: bool) {
        *self = Self {
            anchor: Some(anchor),
            rectangle,
            end: None,
        };
    }

    /// Returns whether the selected cells changed. A drag selects nothing until
    /// it leaves its first cell.
    pub fn extend(&mut self, point: ViewportPoint) -> bool {
        let changed = self.anchor.is_some() && self.end.or(self.anchor) != Some(point);
        if changed {
            self.end = Some(point);
        }
        changed
    }

    pub fn active(&self) -> bool {
        self.anchor.is_some()
    }

    pub fn selection(&self) -> Option<Selection> {
        Some(Selection::Range {
            start: self.anchor?,
            end: self.end?,
            rectangle: self.rectangle,
        })
    }

    /// Ends the drag and returns what it selected.
    pub fn finish(&mut self) -> Option<Selection> {
        let selection = self.selection();
        *self = Self::default();
        selection
    }
}

impl TerminalView {
    /// Overrides the selection in the current frame.
    pub(crate) fn local_selection(&self) -> Option<LocalSelection> {
        match self.selection_drag.selection() {
            Some(selection) => LocalSelection::of(Some(selection)),
            None => self.sent_selection.selection,
        }
    }

    pub(super) fn has_selection(&self) -> bool {
        match self.local_selection() {
            Some(selection) => selection != LocalSelection::Empty,
            None => self.screen.cells.iter().any(|cell| cell.selected),
        }
    }

    pub(super) fn cell_selected(&self, point: ViewportPoint) -> bool {
        match self.local_selection() {
            Some(selection) => selection.contains(point.x, point.y),
            None => {
                let index = usize::from(point.y) * usize::from(self.screen.cols);
                self.screen
                    .cells
                    .get(index + usize::from(point.x))
                    .is_some_and(|cell| cell.selected)
            }
        }
    }

    /// Where Shift-click extends from, if that cell is in view.
    pub(super) fn selection_anchor(&self) -> Option<(ViewportPoint, bool)> {
        match self.local_selection() {
            Some(LocalSelection::Range {
                start, rectangle, ..
            }) => return Some((start, rectangle)),
            Some(LocalSelection::Empty) => return None,
            None => {}
        }
        let (previous, top) = match &self.screen {
            SharedScreen::Native(frame) => (frame.selection?, frame.top_row),
            SharedScreen::Peer(frame) => (frame.selection?, frame.rendered.top_row),
            _ => return None,
        };
        let y = u16::try_from(previous.anchor.row.checked_sub(top)?).ok()?;
        (y < self.screen.rows).then_some((
            ViewportPoint {
                x: previous.anchor.x,
                y,
            },
            previous.rectangle,
        ))
    }

    pub(super) fn drag_selection_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(point) = self.cell_at(position, true)
            && self.selection_drag.extend(point)
        {
            self.link_press = None;
            cx.notify();
        }
    }

    /// Stores an ongoing drag's selection in the terminal, which copies from it.
    pub(super) fn send_dragged_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(selection) = self.selection_drag.selection() {
            self.select(Some(selection), cx);
        }
    }

    /// Ends a drag, however it ended. Returns whether it selected anything.
    pub(super) fn end_selection_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(selection) = self.selection_drag.finish() else {
            return false;
        };
        if self.failed || self.closing {
            return false;
        }
        self.select(Some(selection), cx);
        true
    }

    pub(super) fn select(&mut self, selection: Option<Selection>, cx: &mut Context<Self>) {
        // Before submitting, as a rejected request must not leave it shown.
        if matches!(self.backend, Backend::Attached(_)) {
            self.sent_selection.send(selection);
        }
        let result = self.apply_presentation(
            shellfox_runtime::PresentationAction::Selection { selection },
            |terminal| terminal.set_selection(selection),
        );
        match result {
            Ok(()) => {
                // Only an accepted, known local selection gesture resets this
                // view's cursor blink. Only inequality matters, so it wraps.
                self.cursor_reset_epoch = self.cursor_reset_epoch.wrapping_add(1);
            }
            Err(error) => {
                self.sent_selection.clear();
                self.status = format!("Selection rejected: {error}");
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
