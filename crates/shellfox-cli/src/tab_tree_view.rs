//! Tabs in tree order for `terminals list` and `session stats|processes`.
//! Tab records are JSON, with `parentId` merged in from `getTabParents`.
use serde_json::Value;
use shellfox_core::{TabId, TabTree};

/// One listed tab: its index in the flat list, its depth below the listing's
/// top, and the box-drawing that goes before its title.
#[derive(Debug, PartialEq)]
pub(crate) struct Row {
    pub index: usize,
    pub depth: usize,
    pub prefix: String,
}

fn id(tab: &Value, key: &str) -> Option<TabId> {
    tab[key].as_str()?.parse().ok()
}

/// `tabs` in tree order: each top-level tab, then its subtabs, siblings in
/// flat order. A tab whose parent isn't listed is top-level. `top` keeps
/// only that tab and its subtabs; None when it isn't listed.
pub(crate) fn rows(tabs: &[Value], top: Option<TabId>) -> Option<Vec<Row>> {
    let ids: Vec<_> = tabs.iter().map(|tab| id(tab, "id")).collect();
    if top.is_none() && ids.iter().any(Option::is_none) {
        // Not a record this host would send; keep it listed, flat.
        return Some(Vec::from_iter((0..tabs.len()).map(|index| Row {
            index,
            depth: 0,
            prefix: String::new(),
        })));
    }
    let tree = TabTree::new(
        tabs.iter()
            .filter_map(|tab| Some((id(tab, "id")?, id(tab, "parentId")))),
    );
    let tops = match top {
        Some(top) if !tree.contains(top) => return None,
        Some(top) => vec![top],
        None => tree.children(None).to_vec(),
    };
    let mut rows = Vec::with_capacity(ids.len());
    let mut walk = Walk {
        tree: &tree,
        ids: &ids,
        rows: &mut rows,
    };
    for tab in tops {
        walk.visit(tab, 0, String::new(), "");
    }
    Some(rows)
}

struct Walk<'a> {
    tree: &'a TabTree,
    ids: &'a [Option<TabId>],
    rows: &'a mut Vec<Row>,
}
impl Walk<'_> {
    /// `prefix` draws this tab's branch; `inherited` continues its parent's lines.
    fn visit(&mut self, tab: TabId, depth: usize, prefix: String, inherited: &str) {
        if let Some(index) = self.ids.iter().position(|id| *id == Some(tab)) {
            self.rows.push(Row {
                index,
                depth,
                prefix,
            });
        }
        let children = self.tree.children(Some(tab));
        for (position, &child) in children.iter().enumerate() {
            let last = position + 1 == children.len();
            let (branch, line) = if last {
                ("└─ ", "   ")
            } else {
                ("├─ ", "│  ")
            };
            self.visit(
                child,
                depth + 1,
                format!("{inherited}{branch}"),
                &format!("{inherited}{line}"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tab(id: TabId, parent: Option<TabId>) -> Value {
        match parent {
            Some(parent) => json!({ "id": id, "parentId": parent }),
            None => json!({ "id": id }),
        }
    }

    #[test]
    fn subtabs_follow_their_parent_with_box_drawing() {
        let [a, b, c, d, e] = [(); 5].map(|()| TabId::new());
        // Flat order: a, d, b, c, e. Tree: a > (b > c, e), d.
        let tabs = [
            tab(a, None),
            tab(d, None),
            tab(b, Some(a)),
            tab(c, Some(b)),
            tab(e, Some(a)),
        ];
        let rows = rows(&tabs, None).unwrap();
        let drawn: Vec<_> = rows
            .iter()
            .map(|row| (row.index, row.depth, row.prefix.as_str()))
            .collect();
        assert_eq!(
            drawn,
            [
                (0, 0, ""),
                (2, 1, "├─ "),
                (3, 2, "│  └─ "),
                (4, 1, "└─ "),
                (1, 0, ""),
            ]
        );
        let subtree: Vec<_> = super::rows(&tabs, Some(b))
            .unwrap()
            .into_iter()
            .map(|row| (row.index, row.depth))
            .collect();
        assert_eq!(subtree, [(2, 0), (3, 1)]);
        assert!(super::rows(&tabs, Some(TabId::new())).is_none());
    }

    #[test]
    fn a_tab_whose_parent_is_not_listed_is_top_level() {
        let (a, b) = (TabId::new(), TabId::new());
        let rows = rows(&[tab(a, Some(TabId::new())), tab(b, Some(a))], None).unwrap();
        assert_eq!(rows.iter().map(|row| row.depth).collect::<Vec<_>>(), [0, 1]);
    }
}
