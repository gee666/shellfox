//! `terminals start|run|wait|open|detach`, each call its own CLI process
//! against a real host: a program gets its arguments and variables, its exit
//! code comes back, and a detached terminal joins a session and leaves it
//! again while its program keeps running.
#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "../../test_dev_helper.rs"]
mod dev_helper;
#[path = "support/fixture.rs"]
mod fixture;
mod support;

use anyhow::{ensure, Context, Result};
use fixture::Fixture;
use serde_json::Value;
use shellfox_service::{
    local::LocalClient,
    local_api::{LocalApiRequest, LocalApiResponse},
};
use std::time::{Duration, Instant};

/// A program printing `SF_VALUE` and its first argument, then exiting with 7.
fn printer() -> Vec<&'static str> {
    if cfg!(windows) {
        // -Command joins its words into one script: the quoted word stays one argument.
        let script = "& { Write-Output ('value=' + $env:SF_VALUE + '|arg=' + $args[0]); exit 7 }";
        vec![
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
            "'a b'",
        ]
    } else {
        let script = "printf 'value=%s|arg=%s\\n' \"$SF_VALUE\" \"$1\"; exit 7";
        vec!["sh", "-c", script, "sh", "a b"]
    }
}
/// A program that echoes one input line, then exits with 3.
fn echo_line() -> Vec<&'static str> {
    if cfg!(windows) {
        let script = "$line = [Console]::In.ReadLine(); Write-Output ('got=' + $line); exit 3";
        vec![
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ]
    } else {
        vec!["sh", "-c", "read line; echo \"got=$line\"; exit 3"]
    }
}
fn words<'a>(head: &[&'a str], program: &[&'a str]) -> Vec<&'a str> {
    let mut words = head.to_vec();
    words.push("--");
    words.extend_from_slice(program);
    words
}
fn detached(host: &Fixture) -> Result<Vec<Value>> {
    Ok(host
        .json(&["terminals", "list", "--detached", "--json"])?
        .as_array()
        .context("records")?
        .clone())
}

#[test]
fn programs_run_detached_join_sessions_and_report_their_exit_code() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = scenario(&host);
    let stopped = host.stop();
    result?;
    stopped
}

fn scenario(host: &Fixture) -> Result<()> {
    // run: the response comes back as data, and the terminal is gone after.
    let run = host.json(&words(
        &["terminals", "run", "--env", "SF_VALUE=from env", "--json"],
        &printer(),
    ))?;
    ensure!(run["exitCode"] == 7, "{run}");
    let output = run["output"].as_str().context("output")?;
    ensure!(output.contains("value=from env|arg=a b"), "{run}");
    ensure!(run["sessionId"].is_null(), "{run}");
    ensure!(detached(host)?.is_empty(), "run left its terminal behind");

    // In plain mode the CLI streams the output and exits with the program's code.
    let plain = host.output(&words(
        &["terminals", "run", "--env", "SF_VALUE=plain"],
        &printer(),
    ))?;
    ensure!(plain.status.code() == Some(7), "{plain:?}");
    ensure!(
        String::from_utf8_lossy(&plain.stdout).contains("value=plain|arg=a b"),
        "{plain:?}"
    );

    // start: a detached program that waits for input.
    let started = host.json(&words(
        &["terminals", "start", "--title", "worker", "--json"],
        &echo_line(),
    ))?;
    let tab = started["tabId"].as_str().context("tabId")?.to_owned();
    ensure!(
        started["sessionId"].is_null() && started["state"] == "open",
        "{started}"
    );
    ensure!(
        detached(host)?.iter().any(|t| t["tabId"] == tab),
        "not listed"
    );

    // open: it becomes the last tab of a session while the program runs.
    let session = host.json(&["session", "create", ".", "--title", "spawn", "--json"])?;
    let session = session["id"].as_str().context("session id")?.to_owned();
    let opened = host.json(&["terminals", "open", &tab, &session, "--json"])?;
    ensure!(
        opened["sessionId"] == session && opened["title"] == "worker",
        "{opened}"
    );
    let tabs = host.json(&["terminals", "list", &session, "--json"])?;
    ensure!(
        tabs.as_array()
            .is_some_and(|tabs| tabs.iter().any(|t| t["id"] == tab)),
        "{tabs}"
    );
    ensure!(
        detached(host)?.is_empty(),
        "an opened terminal is still detached"
    );
    // The session's live records describe the adopted terminal as running.
    let inspected = host.json(&["session", "inspect", &session, "--json"])?;
    ensure!(
        inspected["tabs"].as_array().is_some_and(|tabs| tabs
            .iter()
            .any(|t| t["id"] == tab && t["lifecycle"] == "open")),
        "{inspected}"
    );

    // detach: it leaves the session and keeps running.
    let left = host.json(&["terminals", "detach", &tab, "--json"])?;
    ensure!(
        left["sessionId"].is_null() && left["state"] == "open",
        "{left}"
    );
    let tabs = host.json(&["terminals", "list", &session, "--json"])?;
    ensure!(
        tabs.as_array()
            .is_some_and(|tabs| tabs.iter().all(|t| t["id"] != tab)),
        "{tabs}"
    );

    // A run in a session takes its tab with it; the result stays readable by ID.
    let shown = host.json(&words(
        &[
            "terminals",
            "run",
            &session,
            "--env",
            "SF_VALUE=shown",
            "--json",
        ],
        &printer(),
    ))?;
    ensure!(
        shown["exitCode"] == 7 && shown["sessionId"] == session,
        "{shown}"
    );
    let shown_tab = shown["tabId"].as_str().context("tabId")?;
    wait_until_gone(host, &session, shown_tab)?;
    let kept = host.json(&["terminals", "read", shown_tab, "--json"])?;
    ensure!(kept["state"] == "closed" && kept["exitCode"] == 7, "{kept}");
    ensure!(kept["sessionId"].is_null(), "{kept}");
    let waited = host.json(&["terminals", "wait", shown_tab, "--json"])?;
    ensure!(waited["exitCode"] == 7, "{waited}");
    ensure!(
        detached(host)?.iter().all(|t| t["tabId"] != shown_tab),
        "a finished program is listed"
    );

    opens_in_the_folder_it_belongs_to(host)?;

    // A session's shell tab closes with its shell, so wait says it is gone.
    let shell = host.json(&["terminals", "start", &session, "--json"])?;
    let shell_tab = shell["tabId"].as_str().context("tabId")?;
    ensure!(
        shell["program"].is_null() && shell["sessionId"] == session,
        "{shell}"
    );
    host.json(&["terminals", "write", shell_tab, "exit\r", "--json"])?;
    let (code, gone) =
        host.reply(&["terminals", "wait", shell_tab, "--timeout", "60", "--json"])?;
    // TARGET_LOST if wait saw it running, NOT_FOUND if the tab had already gone.
    let error = gone["error"]["code"].as_str().unwrap_or_default();
    let lost = ["TARGET_LOST", "NOT_FOUND"].contains(&error);
    ensure!(code == 1 && lost, "{gone}");

    // write and wait: the program answers and its exit code comes back.
    host.json(&["terminals", "write", &tab, "hello\r", "--json"])?;
    let waited = host.json(&["terminals", "wait", &tab, "--timeout", "60", "--json"])?;
    ensure!(waited["exitCode"] == 3, "{waited}");
    let plain_wait = host.output(&["terminals", "wait", &tab])?;
    ensure!(plain_wait.status.code() == Some(3), "{plain_wait:?}");
    let read = host.json(&["terminals", "read", &tab, "--json"])?;
    let text: String = read["chunks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["data"].as_str())
        .collect();
    ensure!(text.contains("got=hello"), "{read}");
    ensure!(
        read["state"] == "closed" && read["sessionId"].is_null(),
        "{read}"
    );

    // A finished detached terminal stays until it is closed.
    ensure!(detached(host)?
        .iter()
        .any(|t| t["tabId"] == tab && t["exitCode"] == 3));
    host.json(&["terminals", "close", &tab, "--yes", "--json"])?;
    ensure!(detached(host)?.is_empty(), "close left the terminal behind");
    Ok(())
}

/// The host removes an exited program's tab on its own, just after the exit.
fn wait_until_gone(host: &Fixture, session: &str, tab: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let tabs = host.json(&["terminals", "list", session, "--json"])?;
        let tabs = tabs.as_array().context("tabs")?;
        if tabs.iter().all(|t| t["id"] != tab) {
            return Ok(());
        }
        ensure!(Instant::now() < deadline, "{tab} kept its tab");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn finished_subtabs_leave_no_tab_and_only_the_newest_results() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = (|| {
        let session = host.json(&["session", "create", ".", "--json"])?;
        let session = session["id"].as_str().context("session id")?.to_owned();
        let parent = host.json(&["terminals", "start", &session, "--json"])?;
        let parent = parent["tabId"].as_str().context("tabId")?.to_owned();
        let quick: &[&str] = if cfg!(windows) {
            &["cmd.exe", "/c", "exit 5"]
        } else {
            &["sh", "-c", "exit 5"]
        };
        let mut finished = Vec::new();
        // One more than the host keeps results for.
        for _ in 0..17 {
            let run = host.json(&words(
                &["terminals", "run", "--parent", &parent, "--json"],
                quick,
            ))?;
            ensure!(run["exitCode"] == 5, "{run}");
            let tab = run["tabId"].as_str().context("tabId")?.to_owned();
            wait_until_gone(&host, &session, &tab)?;
            finished.push(tab);
        }
        let (code, oldest) = host.reply(&["terminals", "read", &finished[0], "--json"])?;
        ensure!(
            code == 1 && oldest["error"]["code"] == "NOT_FOUND",
            "{oldest}"
        );
        let newest = host.json(&["terminals", "wait", &finished[16], "--json"])?;
        ensure!(newest["exitCode"] == 5, "{newest}");
        // The parent outlives its subtabs.
        let left = host.json(&["terminals", "list", &session, "--json"])?;
        ensure!(
            left.as_array()
                .is_some_and(|tabs| tabs.iter().any(|t| t["id"] == parent)),
            "{left}"
        );
        Ok(())
    })();
    let stopped = host.stop();
    result?;
    stopped
}

#[test]
fn the_terminal_limit_is_a_setting_and_counts_only_running_terminals() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = (|| {
        let limit = |count: u32| {
            let input = format!(r#"{{"maxTerminals":{count}}}"#);
            let saved = host.json(&["settings", "update", "--input", &input, "--json"])?;
            ensure!(saved["maxTerminals"] == count, "{saved}");
            Ok(())
        };
        let (code, _) = host.reply(&[
            "settings",
            "update",
            "--input",
            r#"{"maxTerminals":257}"#,
            "--json",
        ])?;
        ensure!(code != 0, "257 terminals were accepted");
        let start = words(&["terminals", "start", "--json"], &echo_line());
        let started = |reply: Value| reply["tabId"].as_str().map(str::to_owned).context("tabId");
        limit(2)?;
        let first = started(host.json(&start)?)?;
        started(host.json(&start)?)?;
        let (code, refused) = host.reply(&start)?;
        let message = refused["error"]["message"].as_str().unwrap_or_default();
        ensure!(code == 1 && message.contains("(2)"), "{refused}");
        // A finished one makes room by itself.
        host.json(&["terminals", "write", &first, "done\r", "--json"])?;
        host.json(&["terminals", "wait", &first, "--timeout", "60", "--json"])?;
        started(host.json(&start)?)?;
        // So does a higher limit, at once. A lower one closes nothing.
        limit(3)?;
        started(host.json(&start)?)?;
        limit(1)?;
        ensure!(
            detached(&host)?
                .iter()
                .filter(|t| t["state"] == "open")
                .count()
                == 3
        );
        ensure!(host.reply(&start)?.0 == 1, "a start passed the lower limit");
        Ok(())
    })();
    let stopped = host.stop();
    result?;
    stopped
}

#[test]
fn a_start_that_fails_or_is_refused_leaves_no_tab() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = (|| {
        let session = host.json(&["session", "create", ".", "--json"])?;
        let session = session["id"].as_str().context("session id")?.to_owned();
        let tabs = || {
            let listed = host.json(&["terminals", "list", &session, "--json"])?;
            let ids = listed.as_array().context("tabs")?.iter();
            Ok::<_, anyhow::Error>(ids.map(|t| t["id"].clone()).collect::<Vec<_>>())
        };
        let before = tabs()?;
        let root = before[0].as_str().context("root")?;
        let missing = ["shellfox-no-such-program"];
        let start = ["terminals", "start", "--parent", root, "--json"];
        let (code, reply) = host.reply(&words(&start, &missing))?;
        ensure!(
            code == 1 && reply["error"]["code"] == "LAUNCH_FAILED",
            "{reply}"
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while tabs()? != before {
            ensure!(Instant::now() < deadline, "a failed start left its tab");
            std::thread::sleep(Duration::from_millis(50));
        }
        // At the limit no tab is added in the first place.
        let one = r#"{"maxTerminals":1}"#;
        host.json(&["settings", "update", "--input", one, "--json"])?;
        let program = words(&start, &echo_line());
        let create = ["terminals", "create", &session, "--json"];
        for refused in [&program[..], &create[..]] {
            let (code, reply) = host.reply(refused)?;
            let message = reply["error"]["message"].as_str().unwrap_or_default();
            ensure!(
                code == 1 && reply["error"]["code"] == "LAUNCH_FAILED",
                "{reply}"
            );
            ensure!(message.contains("(1)"), "{reply}");
            ensure!(tabs()? == before, "a refused start left a tab");
        }
        Ok(())
    })();
    let stopped = host.stop();
    result?;
    stopped
}

#[test]
fn a_program_tab_closed_by_hand_leaves_no_exit_code() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = (|| {
        let session = host.json(&["session", "create", ".", "--json"])?;
        let session = session["id"].as_str().context("session id")?.to_owned();
        let start = ["terminals", "start", &session, "--json"];
        let started = host.json(&words(&start, &echo_line()))?;
        let tab = started["tabId"].as_str().context("tabId")?.to_owned();
        let wait = ["terminals", "wait", &tab, "--timeout", "60", "--json"];
        let (code, waited) = std::thread::scope(|scope| {
            let waiter = scope.spawn(|| host.reply(&wait));
            host.json(&["terminals", "close", &tab, "--yes", "--json"])?;
            waiter.join().expect("waiter")
        })?;
        // TARGET_LOST if wait saw it running, NOT_FOUND if the close came first.
        let error = waited["error"]["code"].as_str().unwrap_or_default();
        let lost = ["TARGET_LOST", "NOT_FOUND"].contains(&error);
        ensure!(code == 1 && lost, "{waited}");
        let (code, late) = host.reply(&["terminals", "wait", &tab, "--json"])?;
        ensure!(code == 1 && late["error"]["code"] == "NOT_FOUND", "{late}");
        Ok(())
    })();
    let stopped = host.stop();
    result?;
    stopped
}

/// The caller's folder is this package's; a tab in a named session or under a
/// named parent must not open there.
fn opens_in_the_folder_it_belongs_to(host: &Fixture) -> Result<()> {
    let (home, sub) = (host.data.join("home"), host.data.join("home").join("sub"));
    std::fs::create_dir_all(&sub)?;
    let text = |path: &std::path::Path| path.to_str().map(str::to_owned).context("UTF-8 path");
    let session = host.json(&["session", "create", &text(&home)?, "--json"])?;
    let id = session["id"].as_str().context("session id")?.to_owned();
    let start = |rest: &[&str]| host.json(&[&["terminals", "start", "--json"], rest].concat());
    let own = start(&[&id])?;
    ensure!(own["cwd"] == session["cwd"], "{own} not in {session}");
    let elsewhere = start(&[&id, "--cwd", &text(&sub)?])?;
    ensure!(elsewhere["cwd"] != session["cwd"], "{elsewhere}");
    let parent = elsewhere["tabId"].as_str().context("tabId")?;
    let below = start(&["--parent", parent])?;
    ensure!(
        below["cwd"] == elsewhere["cwd"],
        "{below} not in {elsewhere}"
    );
    host.json(&["session", "delete", &id, "--yes", "--json"])?;
    Ok(())
}

#[test]
fn detaching_takes_control_from_the_view_that_showed_the_tab() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper.clone(), digest)?;
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let session = host.json(&["session", "create", ".", "--json"])?;
            let session = session["id"].as_str().context("session id")?.to_owned();
            let started = host.json(&["terminals", "start", &session, "--json"])?;
            let tab = started["tabId"].as_str().context("tabId")?.to_owned();
            // The "desktop" shows the tab and holds its control.
            let desktop = LocalClient::connect(&host.data, &helper, digest).await?;
            let attach = LocalApiRequest::Attach {
                tab: tab.parse()?,
                takeover: false,
            };
            ensure!(matches!(
                desktop.execute(attach).await?,
                LocalApiResponse::Attachment(_)
            ));
            let (code, _) = host.reply(&["terminals", "write", &tab, "x", "--json"])?;
            ensure!(
                code != 0,
                "a write without --take reached a controlled terminal"
            );
            // Once detached no client shows it, so no client keeps its control.
            host.json(&["terminals", "detach", &tab, "--json"])?;
            host.json(&["terminals", "write", &tab, "x", "--json"])?;
            host.json(&["terminals", "close", &tab, "--yes", "--json"])?;
            let _ = desktop.disconnect().await;
            Ok(())
        });
    let stopped = host.stop();
    result?;
    stopped
}

#[test]
fn a_missing_program_fails_to_start_and_leaves_nothing_behind() -> Result<()> {
    let (helper, digest) = dev_helper::helper()?;
    let host = Fixture::start(helper, digest)?;
    let result = (|| {
        let (code, reply) = host.reply(&[
            "terminals",
            "start",
            "--json",
            "--",
            "shellfox-no-such-program",
        ])?;
        ensure!(code == 1 && reply["ok"] == false, "{reply}");
        ensure!(
            detached(&host)?.is_empty(),
            "a failed start left a terminal"
        );
        Ok(())
    })();
    let stopped = host.stop();
    result?;
    stopped
}
