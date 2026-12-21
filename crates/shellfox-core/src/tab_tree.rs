//! Parent links between a session's tabs. The flat tab order is the only
//! order: siblings keep their relative position in it. Every client reads the
//! tree through this one helper, so they agree on orphans and order.
use crate::TabId;
use std::collections::HashMap;

/// Top-level tabs have depth 0, so the deepest subtab has depth `MAX_TAB_DEPTH - 1`.
pub const MAX_TAB_DEPTH: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct TabTree {
    order: Vec<TabId>,
    parents: HashMap<TabId, Option<TabId>>,
    children: HashMap<Option<TabId>, Vec<TabId>>,
}

impl TabTree {
    /// Takes tabs in flat order. A parent missing from the input (hidden,
    /// filtered or closed) makes the tab a root, and so does a link that would
    /// close a loop in corrupt input.
    pub fn new(tabs: impl IntoIterator<Item = (TabId, Option<TabId>)>) -> Self {
        let tabs: Vec<_> = tabs.into_iter().collect();
        let declared: HashMap<_, _> = tabs.iter().copied().collect();
        let mut parents = HashMap::with_capacity(tabs.len());
        for &(id, parent) in &tabs {
            let parent = parent.filter(|parent| declared.contains_key(parent));
            let parent = parent.filter(|&parent| !loops(&declared, id, parent));
            parents.insert(id, parent);
        }
        let mut order = Vec::with_capacity(parents.len());
        let mut children: HashMap<Option<TabId>, Vec<TabId>> = HashMap::new();
        for &(id, _) in &tabs {
            if order.contains(&id) {
                continue;
            }
            order.push(id);
            children.entry(parents[&id]).or_default().push(id);
        }
        Self {
            order,
            parents,
            children,
        }
    }

    /// The tree of the tabs `keep` accepts. A tab whose parent is dropped hangs
    /// from its nearest kept ancestor, so hiding a tab never moves its subtabs
    /// to the top level.
    pub fn visible(&self, keep: impl Fn(TabId) -> bool) -> Self {
        Self::new(self.order.iter().filter(|&&id| keep(id)).map(|&id| {
            let parent = self.ancestors(id).into_iter().find(|&tab| keep(tab));
            (id, parent)
        }))
    }

    /// All tabs in flat order.
    pub fn tabs(&self) -> &[TabId] {
        &self.order
    }

    /// The tab to show once `gone` disappears, read from the tree that still
    /// had it. When `gone` went with its ancestors, it starts from the topmost
    /// one that went: its nearest earlier sibling, then the next one, then the
    /// nearest ancestor that `alive` accepts. None leaves the choice to the
    /// caller, normally the first top-level tab.
    pub fn successor(&self, gone: TabId, alive: impl Fn(TabId) -> bool) -> Option<TabId> {
        let gone = self
            .ancestors(gone)
            .into_iter()
            .take_while(|&tab| !alive(tab))
            .last()
            .unwrap_or(gone);
        let siblings = self.siblings(gone);
        let index = siblings.iter().position(|&tab| tab == gone)?;
        siblings[..index]
            .iter()
            .rev()
            .chain(&siblings[index + 1..])
            .copied()
            .find(|&tab| alive(tab))
            .or_else(|| self.ancestors(gone).into_iter().find(|&tab| alive(tab)))
    }

    pub fn contains(&self, id: TabId) -> bool {
        self.parents.contains_key(&id)
    }

    pub fn parent(&self, id: TabId) -> Option<TabId> {
        self.parents.get(&id).copied().flatten()
    }

    /// Children of `parent` in flat order; `None` gives the top level.
    pub fn children(&self, parent: Option<TabId>) -> &[TabId] {
        self.children.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// The tabs on `id`'s level, `id` included. Empty for an unknown tab.
    pub fn siblings(&self, id: TabId) -> &[TabId] {
        if self.contains(id) {
            self.children(self.parent(id))
        } else {
            &[]
        }
    }

    /// Nearest first; empty for a root.
    pub fn ancestors(&self, id: TabId) -> Vec<TabId> {
        let mut ancestors = Vec::new();
        let mut current = self.parent(id);
        while let Some(parent) = current {
            ancestors.push(parent);
            current = self.parent(parent);
        }
        ancestors
    }

    /// The top-level tab above `id`, or `id` itself.
    pub fn root(&self, id: TabId) -> TabId {
        self.ancestors(id).last().copied().unwrap_or(id)
    }

    pub fn depth(&self, id: TabId) -> usize {
        self.ancestors(id).len()
    }

    /// `id` and every tab below it, parents before children, siblings in order.
    pub fn subtree(&self, id: TabId) -> Vec<TabId> {
        if !self.contains(id) {
            return Vec::new();
        }
        let mut order = Vec::new();
        let mut stack = vec![id];
        while let Some(next) = stack.pop() {
            order.push(next);
            stack.extend(self.children(Some(next)).iter().rev());
        }
        order
    }

    pub fn descendant_count(&self, id: TabId) -> usize {
        self.subtree(id).len().saturating_sub(1)
    }

    /// Levels below `id`, 0 for a leaf.
    pub fn height(&self, id: TabId) -> usize {
        self.children(Some(id))
            .iter()
            .map(|&child| self.height(child) + 1)
            .max()
            .unwrap_or(0)
    }
}

/// Whether following parents from `parent` reaches `id` again.
fn loops(declared: &HashMap<TabId, Option<TabId>>, id: TabId, parent: TabId) -> bool {
    let mut current = Some(parent);
    for _ in 0..=declared.len() {
        match current {
            Some(tab) if tab == id => return true,
            Some(tab) => current = declared.get(&tab).copied().flatten(),
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(count: usize) -> Vec<TabId> {
        (0..count).map(|_| TabId::new()).collect()
    }

    #[test]
    fn levels_keep_flat_order() {
        let t = ids(5);
        // t0 ─┬ t2 ─ t4
        //     └ t3
        // t1
        let tree = TabTree::new([
            (t[0], None),
            (t[1], None),
            (t[2], Some(t[0])),
            (t[3], Some(t[0])),
            (t[4], Some(t[2])),
        ]);
        assert_eq!(tree.children(None), &[t[0], t[1]]);
        assert_eq!(tree.children(Some(t[0])), &[t[2], t[3]]);
        assert_eq!(tree.siblings(t[3]), &[t[2], t[3]]);
        assert_eq!(tree.ancestors(t[4]), vec![t[2], t[0]]);
        assert_eq!(tree.root(t[4]), t[0]);
        assert_eq!(tree.root(t[1]), t[1]);
        assert_eq!(tree.depth(t[4]), 2);
        assert_eq!(tree.subtree(t[0]), vec![t[0], t[2], t[4], t[3]]);
        assert_eq!(tree.descendant_count(t[0]), 3);
        assert_eq!(tree.height(t[0]), 2);
        assert_eq!(tree.height(t[1]), 0);
    }

    #[test]
    fn hidden_tabs_hand_their_subtabs_to_the_nearest_kept_ancestor() {
        let t = ids(4);
        // t0 ─ t1 ─ t2, t3 under t1
        let tree = TabTree::new([
            (t[0], None),
            (t[1], Some(t[0])),
            (t[2], Some(t[1])),
            (t[3], Some(t[1])),
        ]);
        let visible = tree.visible(|id| id != t[1]);
        assert_eq!(visible.tabs(), &[t[0], t[2], t[3]]);
        assert_eq!(visible.children(Some(t[0])), &[t[2], t[3]]);
        let rootless = tree.visible(|id| id != t[0]);
        assert_eq!(rootless.children(None), &[t[1]]);
    }

    #[test]
    fn successor_prefers_siblings_then_ancestors() {
        let t = ids(5);
        let tree = TabTree::new([
            (t[0], None),
            (t[1], Some(t[0])),
            (t[2], Some(t[0])),
            (t[3], Some(t[0])),
            (t[4], None),
        ]);
        assert_eq!(tree.successor(t[2], |id| id != t[2]), Some(t[1]));
        assert_eq!(tree.successor(t[1], |id| id != t[1]), Some(t[2]));
        let only_parent = |id| id == t[0] || id == t[4];
        assert_eq!(tree.successor(t[2], only_parent), Some(t[0]));
        assert_eq!(tree.successor(t[0], |id| id == t[4]), Some(t[4]));
        assert_eq!(tree.successor(t[0], |_| false), None);
        // t2 went with its parent t0: start from t0, not from t2.
        let with_parent = |id| id != t[0] && id != t[2];
        assert_eq!(tree.successor(t[2], with_parent), Some(t[4]));
    }

    #[test]
    fn missing_parents_and_loops_become_roots() {
        let t = ids(4);
        let hidden = TabId::new();
        let tree = TabTree::new([
            (t[0], Some(hidden)),
            (t[1], Some(t[2])),
            (t[2], Some(t[1])),
            (t[3], Some(t[3])),
        ]);
        assert_eq!(tree.parent(t[0]), None);
        assert_eq!(tree.parent(t[3]), None);
        // Each link of the loop sees itself again, so both are roots.
        assert_eq!(tree.children(None), &[t[0], t[1], t[2], t[3]]);
        assert!(tree.siblings(hidden).is_empty());
        assert!(tree.subtree(hidden).is_empty());
    }
}
