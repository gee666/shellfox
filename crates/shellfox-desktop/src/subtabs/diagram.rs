//! Rows of the tree panel: one node per tab, parents first, with the connector
//! cells that draw elbow lines from each parent to its children.
use shellfox_core::{TabId, TabTree};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    /// No line, because the ancestor in this column has no later sibling.
    Blank,
    /// A line passing down to a later sibling of an ancestor.
    Pass,
    /// The node's own connector, with siblings below it.
    Tee,
    /// The node's own connector, as the last child.
    Elbow,
}

/// One connector column. The flags mark the parts on the path to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) link: Link,
    pub(crate) upper: bool,
    pub(crate) lower: bool,
    pub(crate) arm: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) id: TabId,
    /// One cell per level below the root; empty for the root.
    pub(crate) cells: Vec<Cell>,
    pub(crate) descendants: usize,
    /// On the path from the root to the selection, the selection included.
    pub(crate) on_path: bool,
}

/// The subtree of `root` in display order. The path to `selected` is marked
/// when the selection is inside it.
pub(crate) fn rows(tree: &TabTree, root: TabId, selected: Option<TabId>) -> Vec<Row> {
    let order = tree.subtree(root);
    let index: HashMap<_, _> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let path: HashSet<TabId> = selected
        .filter(|id| index.contains_key(id))
        .map(|id| {
            let mut path = tree.ancestors(id);
            path.push(id);
            path.into_iter()
                .filter(|tab| index.contains_key(tab))
                .collect()
        })
        .unwrap_or_default();
    // Row index of each parent's child on the path.
    let path_child: HashMap<TabId, usize> = path
        .iter()
        .filter_map(|&id| Some((tree.parent(id)?, index[&id])))
        .collect();
    let has_later_sibling = |id: TabId| tree.siblings(id).last() != Some(&id);
    let base = tree.depth(root);
    order
        .iter()
        .enumerate()
        .map(|(row, &id)| {
            // The chain from just below the root down to this node.
            let mut chain: Vec<TabId> = std::iter::once(id)
                .chain(tree.ancestors(id))
                .take(tree.depth(id) - base)
                .collect();
            chain.reverse();
            let cells = chain
                .iter()
                .map(|&node| {
                    let target = tree.parent(node).and_then(|parent| path_child.get(&parent));
                    let reaches = |beyond: bool| {
                        target.is_some_and(|&at| if beyond { at > row } else { at >= row })
                    };
                    if node == id {
                        let tee = has_later_sibling(node);
                        Cell {
                            link: if tee { Link::Tee } else { Link::Elbow },
                            upper: reaches(false),
                            lower: tee && reaches(true),
                            arm: path.contains(&node),
                        }
                    } else {
                        let pass = has_later_sibling(node);
                        let accent = pass && reaches(true);
                        Cell {
                            link: if pass { Link::Pass } else { Link::Blank },
                            upper: accent,
                            lower: accent,
                            arm: false,
                        }
                    }
                })
                .collect();
            Row {
                id,
                cells,
                descendants: tree.descendant_count(id),
                on_path: path.contains(&id),
            }
        })
        .collect()
}

/// The node keyboard focus moves to from `from`, by arrow key.
pub(crate) fn step(tree: &TabTree, rows: &[Row], from: TabId, key: &str) -> Option<TabId> {
    let at = rows.iter().position(|row| row.id == from)?;
    let target = match key {
        "up" => rows.get(at.checked_sub(1)?)?.id,
        "down" => rows.get(at + 1)?.id,
        "left" => tree.parent(from)?,
        "right" => *tree.children(Some(from)).first()?,
        "home" => rows.first()?.id,
        "end" => rows.last()?.id,
        _ => return None,
    };
    rows.iter().any(|row| row.id == target).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn cell(link: Link, upper: bool, lower: bool, arm: bool) -> Cell {
        Cell {
            link,
            upper,
            lower,
            arm,
        }
    }

    /// r ─┬ a ─┬ a1
    ///    │    └ a2
    ///    └ b ── b1
    fn fixture() -> (Vec<TabId>, TabTree) {
        let t: Vec<_> = (0..6).map(|_| TabId::new()).collect();
        let tree = TabTree::new([
            (t[0], None),
            (t[1], Some(t[0])),
            (t[2], Some(t[1])),
            (t[3], Some(t[1])),
            (t[4], Some(t[0])),
            (t[5], Some(t[4])),
        ]);
        (t, tree)
    }

    #[test]
    fn rows_draw_tees_elbows_and_passing_lines() {
        let (t, tree) = fixture();
        let rows = rows(&tree, t[0], None);
        let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
        assert_eq!(ids, t);
        let plain = |link| cell(link, false, false, false);
        let cells: Vec<_> = rows.iter().map(|row| row.cells.clone()).collect();
        assert_eq!(cells[0], vec![]);
        assert_eq!(cells[1], vec![plain(Link::Tee)]);
        assert_eq!(cells[2], vec![plain(Link::Pass), plain(Link::Tee)]);
        assert_eq!(cells[3], vec![plain(Link::Pass), plain(Link::Elbow)]);
        assert_eq!(cells[4], vec![plain(Link::Elbow)]);
        assert_eq!(cells[5], vec![plain(Link::Blank), plain(Link::Elbow)]);
        assert_eq!(rows[0].descendants, 5);
        assert_eq!(rows[1].descendants, 2);
        assert!(rows.iter().all(|row| !row.on_path));
    }

    #[test]
    fn the_path_to_the_selection_is_marked_down_to_its_node() {
        let (t, tree) = fixture();
        let rows = rows(&tree, t[0], Some(t[5]));
        let on_path: Vec<_> = rows.iter().map(|row| row.on_path).collect();
        assert_eq!(on_path, [true, false, false, false, true, true]);
        // The root's line runs past a's subtree down to b.
        assert_eq!(rows[1].cells, vec![cell(Link::Tee, true, true, false)]);
        assert_eq!(
            rows[2].cells,
            vec![
                cell(Link::Pass, true, true, false),
                cell(Link::Tee, false, false, false)
            ]
        );
        assert_eq!(rows[4].cells, vec![cell(Link::Elbow, true, false, true)]);
        assert_eq!(
            rows[5].cells,
            vec![
                cell(Link::Blank, false, false, false),
                cell(Link::Elbow, true, false, true)
            ]
        );

        let first = super::rows(&tree, t[0], Some(t[2]));
        assert_eq!(first[1].cells, vec![cell(Link::Tee, true, false, true)]);
        assert_eq!(
            first[2].cells,
            vec![
                cell(Link::Pass, false, false, false),
                cell(Link::Tee, true, false, true)
            ]
        );
        assert_eq!(
            first[3].cells,
            vec![
                cell(Link::Pass, false, false, false),
                cell(Link::Elbow, false, false, false)
            ]
        );
    }

    #[test]
    fn a_selection_outside_the_subtree_marks_nothing() {
        let (t, tree) = fixture();
        let rows = rows(&tree, t[1], Some(t[5]));
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| !row.on_path));
        assert_eq!(rows[0].cells, vec![]);
        assert_eq!(rows[1].cells.len(), 1);
    }

    #[test]
    fn arrows_walk_rows_parents_and_first_children() {
        let (t, tree) = fixture();
        let rows = rows(&tree, t[0], None);
        assert_eq!(step(&tree, &rows, t[3], "down"), Some(t[4]));
        assert_eq!(step(&tree, &rows, t[4], "up"), Some(t[3]));
        assert_eq!(step(&tree, &rows, t[0], "up"), None);
        assert_eq!(step(&tree, &rows, t[5], "down"), None);
        assert_eq!(step(&tree, &rows, t[3], "left"), Some(t[1]));
        assert_eq!(step(&tree, &rows, t[0], "left"), None);
        assert_eq!(step(&tree, &rows, t[4], "right"), Some(t[5]));
        assert_eq!(step(&tree, &rows, t[5], "right"), None);
        assert_eq!(step(&tree, &rows, t[3], "home"), Some(t[0]));
        assert_eq!(step(&tree, &rows, t[1], "end"), Some(t[5]));
    }
}
