//! Each local tab's processes, from its PTY's ownership boundary (Windows Job,
//! Linux cgroup or session, macOS session), as guard processes.
use super::model::{GuestTarget, Machine, Process, VictimKey};
use crate::activity::matching::{basename, match_agent};
use shellfox_core::{SettingsProcessRule, TabId};
use shellfox_terminal::inspection::{InspectionCapability, RawProcessEvidence};
use std::collections::HashSet;
use std::path::PathBuf;

/// What the owner tells the worker about one tab.
#[derive(Clone)]
pub struct TabInput {
    pub tab: TabId,
    /// None for a terminal whose processes can't be inspected.
    pub capability: Option<InspectionCapability>,
    /// A WSL tab: where its processes run.
    pub wsl: Option<GuestTarget>,
    pub busy: bool,
    pub cwd: Option<PathBuf>,
}

/// Container engine CLIs: a container created while one runs in a tab is that tab's.
const CONTAINER_CLIS: [&str; 5] = [
    "docker",
    "docker-compose",
    "podman",
    "podman-compose",
    "nerdctl",
];

#[derive(Default)]
pub struct Captured {
    pub processes: Vec<Process>,
    pub agents: HashSet<TabId>,
    /// Windows tabs running `wsl`, whose processes also live in the WSL VM.
    pub nested_wsl: HashSet<TabId>,
    /// Container CLIs running in tabs: the tab and when the CLI started.
    pub container_clis: Vec<(TabId, u64)>,
}
impl Captured {
    pub fn add(&mut self, process: Process, agent: bool) {
        if let Some(tab) = process.tab {
            if agent {
                self.agents.insert(tab);
            }
            if is_container_cli(&process.name) {
                self.container_clis.push((tab, process.started_ms));
            }
        }
        self.processes.push(process);
    }
}
pub fn is_container_cli(name: &str) -> bool {
    let name = name.to_lowercase();
    CONTAINER_CLIS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

pub fn capture_local(tabs: &[TabInput], rules: &[SettingsProcessRule], captured: &mut Captured) {
    let windows = cfg!(windows);
    for input in tabs {
        let Some(evidence) = input.capability.as_ref().and_then(|c| c.capture().ok()) else {
            continue;
        };
        for row in evidence.processes {
            let mut process = convert(input.tab, &row, windows);
            let agent = process_is_agent(&row, rules, windows);
            process.protected |= agent;
            if !row.is_root
                && windows
                && input.wsl.is_none()
                && process.name.eq_ignore_ascii_case("wsl.exe")
            {
                captured.nested_wsl.insert(input.tab);
            }
            captured.add(process, agent);
        }
    }
}
fn text(value: &Option<std::ffi::OsString>) -> Option<String> {
    value.as_ref().map(|v| v.to_string_lossy().into_owned())
}
fn process_is_agent(
    row: &RawProcessEvidence,
    rules: &[SettingsProcessRule],
    windows: bool,
) -> bool {
    let Some(executable) = text(&row.executable).filter(|_| row.accessible) else {
        return false;
    };
    let argv: Option<Vec<String>> = row.argv.as_ref().map(|argv| {
        argv.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    });
    match_agent(
        &executable,
        text(&row.process_name).as_deref(),
        argv.as_deref(),
        rules,
        windows,
    )
    .0
}
fn convert(tab: TabId, row: &RawProcessEvidence, windows: bool) -> Process {
    let executable = text(&row.executable);
    let name = text(&row.process_name)
        .or_else(|| {
            executable
                .as_deref()
                .map(|e| basename(e, windows).to_owned())
        })
        .unwrap_or_default();
    let command_line = row.argv.as_ref().map_or_else(
        || executable.clone().unwrap_or_default(),
        |argv| {
            argv.iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        },
    );
    Process {
        key: VictimKey::Local {
            tab,
            pid: row.identity.pid,
            birth: row.identity.birth,
        },
        tab: Some(tab),
        machine: Machine::Host,
        pid: row.identity.pid,
        parent: row.parent_pid,
        name,
        command_line,
        memory: row.memory_bytes.unwrap_or(0),
        written: row.written_bytes,
        started_ms: row.started_ms.unwrap_or(0),
        root: row.is_root,
        // A process that couldn't be read might be an agent.
        protected: !row.accessible,
    }
}
