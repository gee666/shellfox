//! What the tab strip shows: one level of the tree, the way back up, and a
//! badge on tabs that have subtabs.
use shellfox_core::{TabId, TabTree};
use shellfox_service::activity::AgentState;

/// The selected tab's siblings, in flat order, and where the nav buttons lead.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Level {
    pub(crate) tabs: Vec<TabId>,
    /// The parent new tabs on this level get; None on the top level.
    pub(crate) parent: Option<TabId>,
    /// The top-level tab above the selection; None on the top level.
    pub(crate) to_top: Option<TabId>,
    /// The selection's parent, two or more levels down only. One level down,
    /// To top already leads there.
    pub(crate) up: Option<TabId>,
}

pub(crate) fn level(tree: &TabTree, selected: Option<TabId>) -> Level {
    let Some(selected) = selected.filter(|&id| tree.contains(id)) else {
        return Level {
            tabs: tree.children(None).to_vec(),
            parent: None,
            to_top: None,
            up: None,
        };
    };
    let ancestors = tree.ancestors(selected);
    Level {
        tabs: tree.siblings(selected).to_vec(),
        parent: ancestors.first().copied(),
        to_top: ancestors.last().copied(),
        up: ancestors.first().copied().filter(|_| ancestors.len() >= 2),
    }
}

/// The tab to show. That is the selection while `tree` has it, else its
/// successor in `before`, the tree that still had it, else the first top-level tab.
pub(crate) fn resolve(tree: &TabTree, before: &TabTree, selected: Option<TabId>) -> Option<TabId> {
    selected
        .filter(|&id| tree.contains(id))
        .or_else(|| selected.and_then(|id| before.successor(id, |tab| tree.contains(tab))))
        .or_else(|| tree.children(None).first().copied())
}

/// The child to show when entering `id`'s subtabs. That is the most recently
/// used one, else the first.
pub(crate) fn enter(
    tree: &TabTree,
    id: TabId,
    recent: impl FnOnce(&[TabId]) -> Option<TabId>,
) -> Option<TabId> {
    let children = tree.children(Some(id));
    recent(children)
        .filter(|child| children.contains(child))
        .or_else(|| children.first().copied())
}

/// Higher is more urgent. The same order picks a session's sidebar dot.
pub(crate) fn urgency(state: AgentState) -> i8 {
    match state {
        AgentState::Error => 3,
        AgentState::Busy => 2,
        AgentState::Running => 1,
        AgentState::Shell => 0,
        AgentState::Settled => -1,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Badge {
    pub(crate) count: usize,
    /// The most urgent status below the tab.
    pub(crate) state: AgentState,
}

pub(crate) fn badge(
    tree: &TabTree,
    id: TabId,
    state: impl Fn(TabId) -> AgentState,
) -> Option<Badge> {
    let subtree = tree.subtree(id);
    let below = subtree.get(1..).filter(|below| !below.is_empty())?;
    Some(Badge {
        count: below.len(),
        state: below
            .iter()
            .map(|&tab| state(tab))
            .max_by_key(|&state| urgency(state))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// t0 ─┬ t2 ─ t4
    ///     └ t3
    /// t1
    fn fixture() -> (Vec<TabId>, TabTree) {
        let t: Vec<_> = (0..5).map(|_| TabId::new()).collect();
        let tree = TabTree::new([
            (t[0], None),
            (t[1], None),
            (t[2], Some(t[0])),
            (t[3], Some(t[0])),
            (t[4], Some(t[2])),
        ]);
        (t, tree)
    }

    #[test]
    fn the_strip_shows_the_selected_level_with_nav_targets() {
        let (t, tree) = fixture();
        let top = level(&tree, Some(t[1]));
        assert_eq!(top.tabs, vec![t[0], t[1]]);
        assert_eq!((top.parent, top.to_top, top.up), (None, None, None));
        assert_eq!(level(&tree, None), top);
        assert_eq!(level(&tree, Some(TabId::new())), top);

        let child = level(&tree, Some(t[3]));
        assert_eq!(child.tabs, vec![t[2], t[3]]);
        assert_eq!(
            (child.parent, child.to_top, child.up),
            (Some(t[0]), Some(t[0]), None)
        );

        let grandchild = level(&tree, Some(t[4]));
        assert_eq!(grandchild.tabs, vec![t[4]]);
        assert_eq!(
            (grandchild.parent, grandchild.to_top, grandchild.up),
            (Some(t[2]), Some(t[0]), Some(t[2]))
        );
    }

    #[test]
    fn a_hidden_parent_hands_its_subtabs_to_the_nearest_visible_ancestor() {
        let (t, tree) = fixture();
        let visible = tree.visible(|id| id != t[2]);
        let strip = level(&visible, Some(t[4]));
        assert_eq!(strip.tabs, vec![t[3], t[4]]);
        assert_eq!((strip.to_top, strip.up), (Some(t[0]), None));
    }

    #[test]
    fn a_vanished_selection_moves_to_its_successor_then_the_first_root() {
        let (t, before) = fixture();
        let without = |gone: &[TabId]| {
            TabTree::new(
                before
                    .tabs()
                    .iter()
                    .filter(|id| !gone.contains(id))
                    .map(|&id| (id, before.parent(id))),
            )
        };
        assert_eq!(resolve(&before, &before, Some(t[3])), Some(t[3]));
        assert_eq!(resolve(&without(&[t[3]]), &before, Some(t[3])), Some(t[2]));
        assert_eq!(resolve(&without(&[t[4]]), &before, Some(t[4])), Some(t[2]));
        let subtree = without(&[t[2], t[3], t[4]]);
        assert_eq!(resolve(&subtree, &before, Some(t[4])), Some(t[0]));
        assert_eq!(
            resolve(&without(&[t[0], t[2], t[3], t[4]]), &before, Some(t[3])),
            Some(t[1])
        );
        assert_eq!(resolve(&before, &before, None), Some(t[0]));
        assert_eq!(resolve(&TabTree::default(), &before, Some(t[0])), None);
    }

    #[test]
    fn closing_the_selections_parent_moves_to_the_parents_sibling() {
        let t: Vec<_> = (0..4).map(|_| TabId::new()).collect();
        // A ─┬ B ─ B1
        //    └ C
        let edges = [
            (t[0], None),
            (t[1], Some(t[0])),
            (t[2], Some(t[1])),
            (t[3], Some(t[0])),
        ];
        let before = TabTree::new(edges);
        let after = TabTree::new(
            edges
                .into_iter()
                .filter(|(id, _)| ![t[1], t[2]].contains(id)),
        );
        assert_eq!(resolve(&after, &before, Some(t[2])), Some(t[3]));
    }

    #[test]
    fn entering_subtabs_prefers_the_most_recent_child() {
        let (t, tree) = fixture();
        assert_eq!(enter(&tree, t[0], |_| None), Some(t[2]));
        assert_eq!(enter(&tree, t[0], |_| Some(t[3])), Some(t[3]));
        assert_eq!(enter(&tree, t[0], |_| Some(t[1])), Some(t[2]));
        assert_eq!(enter(&tree, t[1], |_| None), None);
    }

    #[test]
    fn the_badge_counts_all_descendants_and_shows_the_most_urgent() {
        let (t, tree) = fixture();
        let state = |id| {
            if id == t[4] {
                AgentState::Busy
            } else if id == t[0] {
                AgentState::Error
            } else {
                AgentState::Shell
            }
        };
        assert_eq!(
            badge(&tree, t[0], state),
            Some(Badge {
                count: 3,
                state: AgentState::Busy
            })
        );
        assert_eq!(
            badge(&tree, t[2], state),
            Some(Badge {
                count: 1,
                state: AgentState::Busy
            })
        );
        assert_eq!(badge(&tree, t[1], state), None);
    }
}
