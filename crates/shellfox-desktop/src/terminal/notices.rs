//! Messages a view hands to its window's notice stack.
use super::TerminalView;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalNotice {
    Error(String),
    Info(String),
}
/// Undelivered notices beyond this are dropped; the window drains them every frame.
const MAX_NOTICES: usize = 8;

impl TerminalView {
    /// A refused request: the status line and the window's stack both say why.
    pub(super) fn reject(&mut self, error: impl std::fmt::Display) {
        let error = error.to_string();
        self.post(TerminalNotice::Error(error.clone()));
        self.status = error;
    }

    /// Repeats in a row merge here; the stack merges the rest.
    pub(super) fn post(&mut self, notice: TerminalNotice) {
        if self.notices.last() != Some(&notice) && self.notices.len() < MAX_NOTICES {
            self.notices.push(notice);
        }
    }

    pub(crate) fn take_notices(&mut self) -> Vec<TerminalNotice> {
        std::mem::take(&mut self.notices)
    }
}
