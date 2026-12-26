//! 0.9 `shellfox api` file and visibility methods against a real host.
#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "../../test_dev_helper.rs"]
mod dev_helper;
#[path = "support/fixture.rs"]
mod fixture;
mod support;

use anyhow::{ensure, Context, Result};
use fixture::Fixture;
use serde_json::{json, Value};

#[test]
fn file_methods_keep_their_0_9_shapes() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = run(&host);
    let stopped = host.stop();
    result?;
    stopped
}

fn api(host: &Fixture, method: &str, input: Value) -> Result<(i32, Value)> {
    host.reply(&["api", method, "--input", &input.to_string(), "--json"])
}
fn ok(host: &Fixture, method: &str, input: Value) -> Result<Value> {
    host.json(&["api", method, "--input", &input.to_string(), "--json"])
}

fn run(host: &Fixture) -> Result<()> {
    let project = host.scratch.path().join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(project.join("notes.txt"), "one\n")?;
    let session = host.json(&[
        "session",
        "create",
        project.to_str().context("Unicode")?,
        "--json",
    ])?;
    let id = session["id"].as_str().context("id")?;

    // Relative paths resolve against the session's folder.
    let listed = ok(host, "listFiles", json!({ "sessionId": id, "path": "." }))?;
    ensure!(
        listed["entries"].as_array().is_some_and(|e| e
            .iter()
            .any(|e| e["name"] == "notes.txt" && e["kind"] == "file")),
        "{listed}"
    );
    let read = ok(
        host,
        "readFile",
        json!({ "sessionId": id, "path": "notes.txt" }),
    )?;
    ensure!(
        read["kind"] == "text" && read["text"] == "one\n" && read["revision"].is_string(),
        "{read}"
    );
    let path = read["path"].as_str().context("path")?;
    let written = ok(
        host,
        "writeFile",
        json!({ "path": path, "text": "two\n", "revision": read["revision"] }),
    )?;
    ensure!(
        written["path"] == path && written["size"] == 4 && written["revision"].is_string(),
        "{written}"
    );
    ensure!(std::fs::read_to_string(project.join("notes.txt"))? == "two\n");
    let stale = api(
        host,
        "writeFile",
        json!({ "path": path, "text": "three\n", "revision": read["revision"] }),
    )?;
    ensure!(
        stale.1["error"]["code"] == "FILE_CONFLICT" && stale.0 == 1,
        "{:?}",
        stale.1
    );
    let missing = api(
        host,
        "readFile",
        json!({ "sessionId": id, "path": "absent.txt" }),
    )?;
    ensure!(missing.1["error"]["code"] == "NOT_FOUND", "{:?}", missing.1);

    // A folder larger than one reply is read in pages.
    let large = project.join("large");
    std::fs::create_dir_all(&large)?;
    for index in 0..503 {
        std::fs::write(large.join(format!("file-{index:03}")), "")?;
    }
    let first = ok(
        host,
        "listFiles",
        json!({ "sessionId": id, "path": "large" }),
    )?;
    let rest = ok(
        host,
        "listFiles",
        json!({ "sessionId": id, "path": "large", "offset": 500 }),
    )?;
    ensure!(
        first["truncated"] == true && first["entries"].as_array().map(Vec::len) == Some(500),
        "{first}"
    );
    ensure!(
        rest["truncated"] == false
            && rest["entries"].as_array().map(Vec::len) == Some(3)
            && rest["entries"][2]["name"] == "file-502",
        "{rest}"
    );

    // `~` names the host account's home, with or without a session.
    let home = std::fs::canonicalize(std::env::home_dir().context("home")?)?;
    for input in [
        json!({ "path": "~" }),
        json!({ "sessionId": id, "path": "~" }),
    ] {
        let listed = ok(host, "listFiles", input)?;
        let path = listed["path"].as_str().context("path")?;
        ensure!(std::fs::canonicalize(path)? == home, "{listed}");
    }

    // A link printed under a folder header resolves through that folder.
    let render = project.join("out").join("render");
    std::fs::create_dir_all(&render)?;
    std::fs::write(render.join("clip.mp3"), "")?;
    let link = ok(
        host,
        "resolveFileLink",
        json!({ "sessionId": id, "path": "clip.mp3", "context": ["clip.mp3", "Directory: out/render/"] }),
    )?;
    ensure!(
        link["kind"] == "found"
            && link["path"].as_str().map(std::path::Path::new) == Some(&render.join("clip.mp3")),
        "{link}"
    );

    ensure!(ok(host, "setVisibleSessions", json!({ "sessionIds": [id] }))?["configured"] == true);
    Ok(())
}
