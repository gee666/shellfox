//! Sticky notices that stand for a condition and go away with it.
use super::{Action, Condition, Identity, Notifications, Pushed, Spec};
use std::{collections::HashSet, time::Instant};

impl Notifications {
    /// A sticky notice for a condition that just happened; it shows even if
    /// an earlier notice for it was closed.
    pub(crate) fn raise(&mut self, condition: Condition, message: String) {
        self.raise_detailed(condition, message, None);
    }

    /// As `raise`, with `details` added to the copied text.
    pub(crate) fn raise_detailed(
        &mut self,
        condition: Condition,
        message: String,
        details: Option<String>,
    ) {
        self.waived.remove(&condition);
        let spec = Spec::condition(condition, message).details(details);
        self.push(spec, Instant::now());
    }

    /// Keeps a sticky notice up while `condition` holds, unless closed by hand.
    pub(crate) fn hold(
        &mut self,
        condition: Condition,
        message: String,
        action: Option<Action>,
    ) -> bool {
        let identity = Identity::Condition(condition.clone());
        if let Some(notice) = self.notices.iter_mut().find(|n| n.identity == identity) {
            let changed = notice.message != message;
            notice.message = message;
            return changed;
        }
        if self.waived.contains(&condition) {
            return false;
        }
        let spec = Spec::condition(condition, message).action(action);
        self.push(spec, Instant::now()) != Pushed::Suppressed
    }

    /// Raises `condition` on a failure and releases it on success.
    pub(crate) fn outcome(&mut self, condition: Condition, failure: Option<String>) {
        match failure {
            Some(message) => self.raise(condition, message),
            None => {
                self.release(&condition);
            }
        }
    }

    /// Holds `condition` while it has a message and releases it once it has none.
    pub(crate) fn hold_while(&mut self, condition: Condition, message: Option<String>) -> bool {
        match message {
            Some(message) => self.hold(condition, message, None),
            None => self.release(&condition),
        }
    }

    /// The condition resolved: its notice goes away.
    pub(crate) fn release(&mut self, condition: &Condition) -> bool {
        self.waived.remove(condition);
        let identity = Identity::Condition(condition.clone());
        let before = self.notices.len();
        self.notices.retain(|notice| notice.identity != identity);
        self.notices.len() != before
    }

    /// Holds one notice per peer in `refused` and releases the others.
    pub(crate) fn hold_peers(&mut self, refused: Vec<(String, String)>) -> bool {
        let held: HashSet<_> = refused.iter().map(|(peer, _)| peer.clone()).collect();
        let stale: Vec<_> = self
            .notices
            .iter()
            .filter_map(|notice| match &notice.identity {
                Identity::Condition(Condition::Peer(peer)) if !held.contains(peer) => {
                    Some(Condition::Peer(peer.clone()))
                }
                _ => None,
            })
            .collect();
        self.waived.retain(
            |condition| !matches!(condition, Condition::Peer(peer) if !held.contains(peer)),
        );
        let mut changed = false;
        for condition in stale {
            changed |= self.release(&condition);
        }
        for (peer, message) in refused {
            changed |= self.hold(Condition::Peer(peer), message, None);
        }
        changed
    }
}
