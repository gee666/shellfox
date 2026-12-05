//! Runtime descriptors describe catalog members only, never hidden reservations.
//! A terminal belongs to the session whose saved tab it is. That can differ
//! from the session it started for: a detached terminal joins one later.
use shellfox_core::{SessionId, Snapshot};
use shellfox_runtime::Identity;
pub(crate) fn contains(snapshot: &Snapshot, identity: Identity) -> bool {
    session_of(snapshot, identity).is_some()
}
pub(crate) fn session_of(snapshot: &Snapshot, identity: Identity) -> Option<SessionId> {
    snapshot
        .sessions
        .iter()
        .find(|session| session.tabs.iter().any(|tab| tab.id == identity.tab_id))
        .map(|session| session.id)
}
