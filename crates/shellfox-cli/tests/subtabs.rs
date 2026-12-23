//! Subtabs through the CLI on a real host: `--parent`, the tree listing,
//! and a parent that exits or is closed, which takes its whole subtree.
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
fn subtabs_list_as_a_tree_and_go_when_their_parent_exits_or_closes() -> Result<()> {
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

    // The middle shell exits: leaf goes with it, root and other stay.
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
    ensure!(ids(host, &session)? == [root.as_str(), &other]);

    // The same for a program: two subtabs, one with its own, go with it.
    let start = ["terminals", "start", "--parent", &root, "--json", "--"];
    let program = host.json(&[&start[..], &reads_line()].concat())?;
    let program = program["tabId"].as_str().context("program")?.to_owned();
    let first = created(host, &["--parent", &program])?;
    let below = created(host, &["--parent", &first])?;
    let second = created(host, &["--parent", &program])?;
    wait("subtabs open", || {
        let listed = tabs(host, &session)?;
        Ok([&first, &below, &second]
            .iter()
            .all(|id| find(&listed, id).is_some_and(|tab| tab["lifecycle"] == "open")))
    })?;
    host.json(&["terminals", "write", &program, "go\r", "--json"])?;
    let waited = host.json(&["terminals", "wait", &program, "--timeout", "60", "--json"])?;
    ensure!(waited["exitCode"] == 3, "{waited}");
    wait("program tab removed", || {
        Ok(find(&tabs(host, &session)?, &program).is_none())
    })?;
    ensure!(ids(host, &session)? == [root.as_str(), &other]);
    let (code, gone) = host.reply(&["terminals", "read", &below, "--json"])?;
    ensure!(
        code == 1 && gone["error"]["code"] == "NOT_FOUND",
        "a subtab outlived the program: {gone}"
    );
    let late = host.json(&["terminals", "wait", &program, "--json"])?;
    ensure!(late["exitCode"] == 3, "{late}");

    // Closing root closes its subtab too and leaves the other top-level tab.
    created(host, &["--parent", &root])?;
    host.json(&["terminals", "close", &root, "--yes", "--json"])?;
    ensure!(ids(host, &session)? == [other]);
    Ok(())
}
fn ids(host: &Fixture, session: &str) -> Result<Vec<String>> {
    Ok(tabs(host, session)?
        .iter()
        .filter_map(|tab| tab["id"].as_str().map(str::to_owned))
        .collect())
}
/// A program that waits for one input line, then exits with 3.
fn reads_line() -> Vec<&'static str> {
    if cfg!(windows) {
        let script = "[Console]::In.ReadLine() | Out-Null; exit 3";
        vec!["powershell.exe", "-NoProfile", "-Command", script]
    } else {
        vec!["sh", "-c", "read line; exit 3"]
    }
}
