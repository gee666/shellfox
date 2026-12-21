use super::*;
use std::collections::HashSet;

/// The subtab links a client may see. `hidden` holds the tabs kept from it
/// (the same set the snapshot filters out); a visible tab under a hidden
/// parent hangs from its nearest visible ancestor, or is top-level.
pub fn tab_parents<'a>(
    sessions: impl IntoIterator<Item = &'a core::Session>,
    hidden: &HashSet<core::TabId>,
) -> AdapterResult<wire::TabParents> {
    let mut tabs = Vec::new();
    for session in sessions {
        let tree = session.tab_tree().visible(|tab| !hidden.contains(&tab));
        for &tab_id in tree.tabs() {
            if let Some(parent_id) = tree.parent(tab_id) {
                wire_identity(tab_id)?;
                wire_identity(parent_id)?;
                tabs.push(wire::TabParent { tab_id, parent_id });
            }
        }
    }
    checked(wire::TabParents { tabs }, "subtab links")
}

/// Whether `tab` or a tab below it is hidden. Closing `tab` closes them all,
/// so a client that can't see one may not close it.
pub fn subtree_hides_tabs(
    session: &core::Session,
    tab: core::TabId,
    hidden: &HashSet<core::TabId>,
) -> bool {
    session
        .tab_tree()
        .subtree(tab)
        .iter()
        .any(|tab| hidden.contains(tab))
}
