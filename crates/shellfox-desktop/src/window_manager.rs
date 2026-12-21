//! Window-local navigation. Snapshot.selection is persisted recent history,
//! not a broadcast instruction to move every window's keyboard destination.
pub mod state;
#[cfg(test)]
mod tests;

use crate::subtabs::level;
use shellfox_core::{Selection, Session, SessionId, Snapshot, TabId, TabTree};
use std::collections::{HashMap, VecDeque};

pub const MAX_REMEMBERED_SESSIONS: usize = 128;
/// Recent tabs kept per session, so entering a level returns to its last tab.
pub const MAX_REMEMBERED_TABS: usize = 32;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InitialSelection {
    Recent,
    Empty,
    Session(SessionId),
    Tab { session: SessionId, tab: TabId },
}
pub struct WindowSelection {
    initial: Option<InitialSelection>,
    selected: Selection,
    /// Grouped by session, least recent session first; most recent tab last.
    remembered: VecDeque<(SessionId, TabId)>,
    /// Trees of the last accepted snapshot, to find a vanished tab's successor.
    trees: HashMap<SessionId, TabTree>,
    revision: Option<u64>,
    epoch: u64,
}
impl WindowSelection {
    pub fn new(initial: InitialSelection) -> Self {
        Self {
            initial: Some(initial),
            selected: Selection::default(),
            remembered: VecDeque::new(),
            trees: HashMap::new(),
            revision: None,
            epoch: 0,
        }
    }
    pub fn selected(&self) -> &Selection {
        &self.selected
    }
    /// Bind delayed close/attach results to this epoch so they cannot move a
    /// newer local selection or focus a different terminal.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn active_tab(&self, session: &Session) -> Option<TabId> {
        self.remembered
            .iter()
            .rev()
            .find(|(id, tab)| *id == session.id && viewable(session, *tab))
            .map(|(_, tab)| *tab)
            .or_else(|| first_tab(session))
    }
    /// The most recently selected of `tabs` in `session`.
    pub fn recent_tab(&self, session: SessionId, tabs: &[TabId]) -> Option<TabId> {
        self.remembered
            .iter()
            .rev()
            .find(|(id, tab)| *id == session && tabs.contains(tab))
            .map(|(_, tab)| *tab)
    }
    pub fn select_session(&mut self, snapshot: &Snapshot, id: SessionId) -> bool {
        let Some(session) = snapshot.sessions.iter().find(|session| session.id == id) else {
            return false;
        };
        self.set(Selection {
            session_id: Some(id),
            tab_id: self.active_tab(session),
        });
        true
    }
    pub fn select_tab(&mut self, snapshot: &Snapshot, session: SessionId, tab: TabId) -> bool {
        if !snapshot
            .sessions
            .iter()
            .any(|item| item.id == session && viewable(item, tab))
        {
            return false;
        }
        self.set(Selection {
            session_id: Some(session),
            tab_id: Some(tab),
        });
        true
    }
    pub fn clear(&mut self) {
        self.set(Selection::default());
    }
    /// Accept only revisioned snapshots. Read recent selection once at startup;
    /// ordinary changes from another window must not select or focus anything.
    pub fn accept_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        if self
            .revision
            .is_some_and(|revision| snapshot.revision < revision)
        {
            return false;
        }
        self.revision = Some(snapshot.revision);
        self.remembered.retain(|(id, tab)| {
            snapshot
                .sessions
                .iter()
                .any(|session| session.id == *id && viewable(session, *tab))
        });
        if let Some(initial) = self.initial.take() {
            let requested = match initial {
                InitialSelection::Empty => Selection::default(),
                InitialSelection::Recent => snapshot.selection.clone(),
                InitialSelection::Session(id) => Selection {
                    session_id: Some(id),
                    tab_id: None,
                },
                InitialSelection::Tab { session, tab } => Selection {
                    session_id: Some(session),
                    tab_id: Some(tab),
                },
            };
            // A missing explicitly saved tab must never redirect input into a
            // different shell. The same rule applies to stale persisted recent.
            let selection = snapshot
                .sessions
                .iter()
                .find(|session| Some(session.id) == requested.session_id)
                .filter(|session| requested.tab_id.is_none_or(|tab| viewable(session, tab)))
                .map(|session| Selection {
                    session_id: Some(session.id),
                    tab_id: requested.tab_id.or_else(|| first_tab(session)),
                })
                .unwrap_or_default();
            self.set(selection);
        } else if let Some(id) = self.selected.session_id {
            if let Some(session) = snapshot.sessions.iter().find(|session| session.id == id) {
                let tab_id = match self.selected.tab_id {
                    Some(tab) => {
                        let tree = session.tab_tree();
                        let before = self.trees.get(&id).unwrap_or(&tree);
                        level::resolve(&tree, before, Some(tab))
                    }
                    None => self.active_tab(session),
                };
                self.set(Selection {
                    session_id: Some(id),
                    tab_id,
                });
            } else {
                let next = snapshot
                    .sessions
                    .first()
                    .map(|session| Selection {
                        session_id: Some(session.id),
                        tab_id: self.active_tab(session),
                    })
                    .unwrap_or_default();
                self.set(next);
            }
        }
        self.trees = snapshot
            .sessions
            .iter()
            .map(|session| (session.id, session.tab_tree()))
            .collect();
        true
    }
    /// Selects the successor of an explicitly closed tab and its subtabs, read
    /// from `before`, the session's tree as the strip showed it. A delayed
    /// response must supply the epoch from before the request.
    pub fn tab_closed(
        &mut self,
        session: SessionId,
        before: &TabTree,
        tab: TabId,
        epoch: u64,
    ) -> bool {
        if self.epoch != epoch
            || self.selected.session_id != Some(session)
            || self.selected.tab_id != Some(tab)
            || !before.contains(tab)
        {
            return false;
        }
        let closed = before.subtree(tab);
        let next = before
            .successor(tab, |id| !closed.contains(&id))
            .or_else(|| {
                before
                    .children(None)
                    .iter()
                    .copied()
                    .find(|id| !closed.contains(id))
            });
        self.set(Selection {
            session_id: Some(session),
            tab_id: next,
        });
        true
    }
    fn set(&mut self, selection: Selection) {
        if self.selected != selection {
            self.selected = selection;
            self.epoch = self.epoch.wrapping_add(1);
        }
        if let (Some(session), Some(tab)) = (self.selected.session_id, self.selected.tab_id) {
            self.remember(session, tab);
        }
    }
    /// Moves the session's group to the back with `tab` last, within both bounds.
    fn remember(&mut self, session: SessionId, tab: TabId) {
        let (mut mine, others): (VecDeque<_>, VecDeque<_>) = self
            .remembered
            .drain(..)
            .partition(|(id, _)| *id == session);
        mine.retain(|(_, item)| *item != tab);
        mine.push_back((session, tab));
        while mine.len() > MAX_REMEMBERED_TABS {
            mine.pop_front();
        }
        self.remembered = others;
        self.remembered.extend(mine);
        let mut sessions = remembered_sessions(&self.remembered);
        while sessions > MAX_REMEMBERED_SESSIONS {
            if let Some(&(oldest, _)) = self.remembered.front() {
                while self.remembered.front().is_some_and(|(id, _)| *id == oldest) {
                    self.remembered.pop_front();
                }
            }
            sessions -= 1;
        }
    }
}
fn remembered_sessions(remembered: &VecDeque<(SessionId, TabId)>) -> usize {
    let changes = remembered
        .iter()
        .zip(remembered.iter().skip(1))
        .filter(|((a, _), (b, _))| a != b)
        .count();
    changes + usize::from(!remembered.is_empty())
}
fn viewable(session: &Session, tab: TabId) -> bool {
    session.tabs.iter().any(|item| item.id == tab)
}
/// A session opens on its first top-level tab.
fn first_tab(session: &Session) -> Option<TabId> {
    session.tab_tree().children(None).first().copied()
}
