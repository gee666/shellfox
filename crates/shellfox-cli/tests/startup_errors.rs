//! A refused host start names its cause, prints the exact repair, exits 3,
//! and starts once the repair flag is given. The desktop host exits 3 only for
//! a typed failure before ready.
#[path = "../../test_dev_helper.rs"]
mod dev_helper;
mod support;
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    io::BufRead,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use support::OwnedHost;

struct Root {
    scratch: tempfile::TempDir,
    data: PathBuf,
    helper: PathBuf,
    digest: String,
}
impl Root {
    fn new() -> Result<Self> {
        let (helper, digest) = dev_helper::helper()?;
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .context("workspace")?
            .join("tmp");
        std::fs::create_dir_all(&tmp)?;
        let scratch = tempfile::Builder::new()
            .prefix("cli-startup-")
            .tempdir_in(&tmp)?;
        let data = scratch.path().join("data");
        std::fs::create_dir(&data)?;
        Ok(Self {
            scratch,
            data,
            helper,
            digest: digest.iter().map(|b| format!("{b:02x}")).collect(),
        })
    }
    fn command(&self, first: &[&str], words: &[&str]) -> Command {
        let mut command = shellfox_test_support::hidden_command(env!("CARGO_BIN_EXE_shellfox-cli"));
        command
            .args(first)
            .arg("--data-dir")
            .arg(&self.data)
            .arg("--helper")
            .arg(&self.helper)
            .args(["--helper-sha256", &self.digest])
            .args(words)
            .current_dir(self.scratch.path())
            .env("NO_COLOR", "1")
            .stdin(Stdio::null());
        command
    }
}

#[test]
fn unexpected_items_are_named_and_the_repair_flag_resumes_the_start() -> Result<()> {
    let root = Root::new()?;
    std::fs::write(root.data.join("notes.txt"), b"mine")?;
    let json = root.command(&[], &["host", "run", "--json"]).output()?;
    ensure!(json.status.code() == Some(3), "exit {:?}", json.status);
    let record: Value = serde_json::from_slice(&json.stdout)?;
    let startup = &record["error"]["startup"];
    ensure!(record["ok"] == false && record["error"]["code"] == "DATA_DIR_UNEXPECTED_ITEMS");
    ensure!(
        startup["items"] == serde_json::json!(["notes.txt"]),
        "{record}"
    );
    ensure!(startup["recovery"] == "repair-data-dir" && startup["recoverable"] == true);

    let human = root.command(&[], &["host", "run"]).output()?;
    let text = String::from_utf8_lossy(&human.stderr);
    ensure!(human.status.code() == Some(3), "exit {:?}", human.status);
    ensure!(
        text.contains("notes.txt")
            && text.contains("--repair-data-dir=move")
            && text.contains("--repair-data-dir=delete"),
        "{text}"
    );
    ensure!(
        root.data.join("notes.txt").is_file(),
        "refusal changed the root"
    );

    let mut host = OwnedHost(
        root.command(&["--repair-data-dir=move"], &["host", "run", "--json"])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    let mut ready = String::new();
    std::io::BufReader::new(host.0.stdout.take().context("stdout")?).read_line(&mut ready)?;
    let ready: Value = serde_json::from_str(&ready).with_context(|| ready.clone())?;
    ensure!(ready["ok"] == true, "{ready}");
    let stop = root
        .command(&[], &["host", "stop", "--yes", "--json"])
        .output()?;
    ensure!(
        stop.status.success(),
        "{}",
        String::from_utf8_lossy(&stop.stdout)
    );
    host.wait(std::time::Duration::from_secs(30))?;
    let aside = std::fs::read_dir(root.scratch.path())?
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("data-unexpected-")
        })
        .context("no moved-aside folder")?;
    ensure!(std::fs::read(aside.path().join("notes.txt"))? == b"mine");
    ensure!(!root.data.join("notes.txt").exists());
    Ok(())
}

/// The desktop host's one line before ready: exit 3 for a typed refusal,
/// 1 for a failure that has no typed cause.
#[test]
fn the_desktop_host_exits_3_only_for_a_typed_start_failure() -> Result<()> {
    let root = Root::new()?;
    std::fs::write(root.data.join("notes.txt"), b"mine")?;
    let ui = root.scratch.path().join("ui");
    let desktop_host = |ui: &Path| {
        let mut command = shellfox_test_support::hidden_command(env!("CARGO_BIN_EXE_shellfox-cli"));
        command
            .arg("--desktop-host")
            .arg(ui)
            .arg("0")
            .arg("--data-dir")
            .arg(&root.data)
            .arg("--helper")
            .arg(&root.helper)
            .args(["--helper-sha256", &root.digest])
            .current_dir(root.scratch.path())
            .stdin(Stdio::piped())
            .stderr(Stdio::null());
        command.output()
    };
    let refused = desktop_host(&ui)?;
    let line = String::from_utf8_lossy(&refused.stdout);
    ensure!(
        refused.status.code() == Some(3),
        "exit {:?}",
        refused.status
    );
    ensure!(
        line.starts_with("shellfox-startup-error {\"code\":\"DATA_DIR_UNEXPECTED_ITEMS\""),
        "{line}"
    );
    // A relative UI path fails before the host starts, with no typed cause.
    let invalid = desktop_host(Path::new("ui"))?;
    let line = String::from_utf8_lossy(&invalid.stdout);
    ensure!(
        invalid.status.code() == Some(1),
        "exit {:?}",
        invalid.status
    );
    ensure!(
        line.starts_with("shellfox-startup-error {\"code\":\"INTERNAL\""),
        "{line}"
    );
    Ok(())
}
