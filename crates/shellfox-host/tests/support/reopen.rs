use shellfox_host::Snapshot;

/// What a reopened store holds: tabs end with the host that made them.
pub fn without_tabs(mut snapshot: Snapshot) -> Snapshot {
    snapshot.sessions.iter_mut().for_each(|s| s.tabs.clear());
    snapshot.selection.tab_id = None;
    snapshot
}
