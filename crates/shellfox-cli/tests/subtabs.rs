//! Subtabs through the CLI on a real host: `--parent`, the tree listing,
//! a parent shell that exits, and a close that takes the whole subtree.
#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "../../test_dev_helper.rs"]
mod dev_helper;
#[path = "support/fixture.rs"]
mod fixture;
mod support;

use anyhow::{ensure, Context, Result};
use fixture::Fixture;
use serde_json::Value;
use std::time::{Duration, Instant};

#[test]
fn subtabs_list_as_a_tree_outlive_their_parent_shell_and_close_with_it() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let mut host = Fixture::start(helper, digest)?;
    let result = run(&mut host);
    let stopped = host.stop();
    result?;
    stopped
}

fn tabs(host: &Fixture, session: &str) -> Result<Vec<Value>> {
    Ok(host
        .json(&["terminals", "list", session, "--json"])?
        .as_array()
        .cloned()
        .unwrap_or_default())
}
fn find<'a>(tabs: &'a [Value], id: &str) -> Option<&'a Value> {
    tabs.iter().find(|tab| tab["id"] == id)
}
fn wait(what: &str, mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done()? {
        ensure!(Instant::now() < deadline, "Timed out: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}
fn created(host: &Fixture, words: &[&str]) -> Result<String> {
    let session = host.json(&[&["terminals", "create"], words, &["--json"]].concat())?;
    let tabs = session["tabs"].as_array().context("tabs")?;
    Ok(tabs.last().context("new tab")?["id"]
        .as_str()
        .context("id")?
        .to_owned())
}

fn run(host: &mut Fixture) -> Result<()> {
    let folder = host.scratch.path().display().to_string();
    let session = host.json(&["session", "create", &folder, "--json"])?;
    let session = session["id"].as_str().context("id")?.to_owned();
    let root = tabs(host, &session)?[0]["id"]
        .as_str()
        .context("root")?
        .to_owned();
    let middle = created(host, &["--parent", &root, "--title", "middle"])?;
    let leaf = created(host, &["--parent", &middle, "--title", "leaf"])?;
    let other = created(host, &[&session, "--title", "other"])?;

    // A session that isn't the parent's is a usage error.
    let (code, _) = host.reply(&["tm", "create", &other, "--parent", &root, "--json"])?;
    ensure!(code == 1 || code == 2, "a foreign session was accepted");

    let listed = tabs(host, &session)?;
    ensure!(find(&listed, &middle).context("middle")?["parentId"] == root.as_str());
    ensure!(find(&listed, &leaf).context("leaf")?["parentId"] == middle.as_str());
    ensure!(find(&listed, &root)
        .context("root")?
        .get("parentId")
        .is_none());
    let tree = host.plain(&["tm", "tree", &session])?;
    ensure!(
        tree.contains("└─ middle") && tree.contains("   └─ leaf"),
        "{tree}"
    );
    let subtree = host.json(&["tm", "list", "--tab", &middle, "--json"])?;
    ensure!(
        subtree.as_array().map(Vec::len) == Some(2),
        "--tab listed {subtree}"
    );

    // The middle shell exits: only its tab goes, and leaf moves up to root.
    wait("shells open", || {
        Ok(tabs(host, &session)?
            .iter()
            .filter(|tab| tab["lifecycle"] == "open")
            .count()
            == 4)
    })?;
    host.json(&["terminals", "write", &middle, "exit\r", "--json"])?;
    wait("exited tab removed", || {
        Ok(find(&tabs(host, &session)?, &middle).is_none())
    })?;
    let listed = tabs(host, &session)?;
    let kept = find(&listed, &leaf).context("leaf was closed")?;
    ensure!(kept["parentId"] == root.as_str(), "{kept}");
    ensure!(kept["lifecycle"] == "open", "leaf stopped: {kept}");

    // Closing root closes leaf too and leaves the other top-level tab.
    host.json(&["terminals", "close", &root, "--yes", "--json"])?;
    let left: Vec<_> = tabs(host, &session)?
        .iter()
        .filter_map(|tab| tab["id"].as_str().map(str::to_owned))
        .collect();
    ensure!(left == [other], "{left:?}");
    Ok(())
}
