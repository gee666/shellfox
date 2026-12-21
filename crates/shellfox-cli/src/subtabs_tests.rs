use super::*;

fn tab(id: TabId, title: &str) -> Value {
    json!({ "id": id, "title": title, "sessionId": SessionId::new(), "lifecycle": "open" })
}
fn link(links: &mut Links, tab: TabId, parent: TabId) {
    links.insert(tab.to_string(), parent.to_string());
}
fn titles(tabs: &[Value]) -> Vec<&str> {
    tabs.iter()
        .map(|tab| tab["title"].as_str().unwrap())
        .collect()
}

#[test]
fn listed_tabs_gain_parent_ids_and_a_tree_in_human_output() {
    let [root, child, grandchild, other] = [(); 4].map(|()| TabId::new());
    let mut tabs = vec![
        tab(root, "root"),
        tab(other, "other"),
        tab(child, "child"),
        tab(grandchild, "grandchild"),
    ];
    let mut links = Links::new();
    link(&mut links, child, root);
    link(&mut links, grandchild, child);
    merge(&mut tabs, &links);
    assert_eq!(tabs[2]["parentId"], root.to_string());
    assert!(tabs[0].get("parentId").is_none());

    // JSON keeps the flat order and plain titles.
    let flat = arrange(tabs.clone(), None, false).unwrap();
    assert_eq!(titles(&flat), ["root", "other", "child", "grandchild"]);
    let human = arrange(tabs.clone(), None, true).unwrap();
    assert_eq!(
        titles(&human),
        ["root", "└─ child", "   └─ grandchild", "other"]
    );
    // --tab keeps one subtree, drawn from its own top.
    let subtree = arrange(tabs.clone(), Some(child), true).unwrap();
    assert_eq!(titles(&subtree), ["child", "└─ grandchild"]);
    let subtree = arrange(tabs.clone(), Some(child), false).unwrap();
    assert_eq!(titles(&subtree), ["child", "grandchild"]);
    assert!(arrange(tabs, Some(TabId::new()), true).is_err());
}

#[test]
fn a_host_without_subtabs_lists_plain_tabs() {
    let tabs = vec![tab(TabId::new(), "a"), tab(TabId::new(), "b")];
    let human = arrange(tabs, None, true).unwrap();
    assert_eq!(titles(&human), ["a", "b"]);
}

#[test]
fn descendants_count_every_level() {
    let [root, a, b, c] = [(); 4].map(|()| TabId::new());
    let mut links = Links::new();
    link(&mut links, a, root);
    link(&mut links, b, root);
    link(&mut links, c, a);
    assert_eq!(descendants(&links, root), 3);
    assert_eq!(descendants(&links, a), 1);
    assert_eq!(descendants(&links, c), 0);
}

#[test]
fn only_an_old_host_answer_hides_subtabs() {
    let failure = |code: &str, retryable: bool| -> anyhow::Error {
        let error = shellfox_protocol::AppError {
            code: serde_json::from_value(json!(code)).unwrap(),
            message: String::new(),
            retryable,
        };
        CliError::app(error)
    };
    assert!(predates(&failure("UNSUPPORTED", false)));
    assert!(predates(&failure("VALIDATION", false)));
    assert!(!predates(&failure("VALIDATION", true)));
    assert!(!predates(&failure("NOT_FOUND", false)));
    assert!(!predates(&anyhow::anyhow!("transport lost")));
}
