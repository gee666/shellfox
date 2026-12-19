//! Which process or container dies first. Shells, agents, `never` entries,
//! Shellfox, container engines, VMs and the desktop session never do, and
//! neither does any process above one of them in its tab, since a kill takes
//! the victim's whole subtree.
use super::history::History;
use super::model::{Machine, Process, VictimKey};
use shellfox_core::{process_pattern_matches, KillPolicy, TabId, UnknownProcesses};
use std::collections::{HashMap, HashSet};

/// Exact names (lowercase, without .exe) that are never killed.
const SYSTEM: [&str; 26] = [
    "shellfox",
    "shellfox-cli",
    "dockerd",
    "containerd",
    "com.docker.backend",
    "com.docker.build",
    "docker desktop",
    "podman-machine",
    "gvproxy",
    "vfkit",
    "vmmem",
    "vmmemwsl",
    "vmcompute",
    "wsl",
    "wslhost",
    "wslrelay",
    "wslservice",
    "explorer",
    "dwm",
    "systemd",
    "init",
    "launchd",
    "windowserver",
    "xorg",
    "xwayland",
    "gnome-shell",
];
/// Console hosts: never picked themselves, but they die with the process
/// they serve, so they don't shield it.
const HELPERS: [&str; 2] = ["conhost", "openconsole"];
/// Name prefixes that are never killed.
const SYSTEM_PREFIXES: [&str; 4] = ["containerd-shim", "qemu-system", "kwin_", "plasmashell"];
/// Growth that marks a process as the one causing the shortage: at least
/// this much, and at least 1% of the machine's memory.
const MIN_GROWTH: u64 = 64 << 20;

/// A process with its subtree, or a container.
#[derive(Clone, Debug)]
pub struct Victim {
    pub key: VictimKey,
    /// Everything the kill must reach: the victim and its descendants.
    pub members: Vec<VictimKey>,
    pub tab: Option<TabId>,
    pub name: String,
    pub display_id: String,
    pub memory: u64,
    pub growth: u64,
    pub write_rate: u64,
    rank: usize,
    started_ms: u64,
}

pub struct Choice<'a> {
    pub policy: &'a KillPolicy,
    pub history: &'a History,
    pub machine: Machine,
    pub machine_total: u64,
    /// Victims that must not be picked again, such as a kill that just failed.
    pub skip: &'a HashSet<VictimKey>,
}
impl Choice<'_> {
    /// Memory: whatever grew most in the window; among the rest, `first`, then
    /// unknown, then `later`, each by size and then newest first.
    pub fn for_memory(&self, processes: &[Process]) -> Vec<Victim> {
        let threshold = MIN_GROWTH.max(self.machine_total / 100);
        let mut victims = self.victims(processes);
        victims.sort_by_key(|v| {
            let growing = v.growth >= threshold;
            (
                !growing,
                std::cmp::Reverse(if growing { v.growth } else { 0 }),
                v.rank,
                std::cmp::Reverse(v.memory),
                std::cmp::Reverse(v.started_ms),
            )
        });
        victims
    }
    /// Disk: the fastest writer; nothing that isn't writing.
    pub fn for_disk(&self, processes: &[Process]) -> Vec<Victim> {
        let mut victims: Vec<_> = self
            .victims(processes)
            .into_iter()
            .filter(|v| v.write_rate > 0)
            .collect();
        victims.sort_by_key(|v| (std::cmp::Reverse(v.write_rate), v.rank));
        victims
    }
    fn victims(&self, processes: &[Process]) -> Vec<Victim> {
        let here: Vec<&Process> = processes
            .iter()
            .filter(|p| p.machine == self.machine)
            .collect();
        let tree = Tree::new(&here);
        let mut ranks = HashMap::new();
        let mut protected = HashSet::new();
        for (index, process) in here.iter().enumerate() {
            if helper(process) {
                continue;
            }
            match rank(process, self.policy) {
                Some(rank) if !process.root && !process.protected => {
                    ranks.insert(index, rank);
                }
                _ => {
                    // Its ancestors would take it with them.
                    for ancestor in tree.ancestors(index) {
                        protected.insert(ancestor);
                    }
                    protected.insert(index);
                }
            }
        }
        ranks
            .into_iter()
            .filter(|(index, _)| !protected.contains(index))
            .filter(|(index, _)| !self.skip.contains(&here[*index].key))
            .map(|(index, rank)| {
                let members: Vec<&Process> =
                    tree.subtree(index).into_iter().map(|i| here[i]).collect();
                let process = here[index];
                Victim {
                    key: process.key.clone(),
                    members: members.iter().map(|m| m.key.clone()).collect(),
                    tab: process.tab,
                    name: process.name.clone(),
                    display_id: process.display_id(),
                    memory: members.iter().map(|m| m.memory).sum(),
                    growth: members.iter().map(|m| self.history.growth(&m.key)).sum(),
                    write_rate: members
                        .iter()
                        .map(|m| self.history.write_rate(&m.key))
                        .sum(),
                    rank,
                    started_ms: process.started_ms,
                }
            })
            .collect()
    }
}

fn helper(process: &Process) -> bool {
    let name = process.name.to_lowercase();
    HELPERS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}
/// The kill order of a process: its place in `first`, then unknown, then its
/// place in `later`. None for one that is never killed.
fn rank(process: &Process, policy: &KillPolicy) -> Option<usize> {
    let name = process.name.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if SYSTEM.contains(&name) || SYSTEM_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return None;
    }
    let matches =
        |pattern: &String| process_pattern_matches(pattern, &process.name, &process.command_line);
    if policy.never.iter().any(matches) {
        return None;
    }
    let unknown = policy.first.len();
    if let Some(index) = policy.first.iter().position(matches) {
        return Some(index);
    }
    if let Some(index) = policy.later.iter().position(matches) {
        return Some(unknown + 1 + index);
    }
    match policy.unknown {
        UnknownProcesses::First => Some(unknown),
        UnknownProcesses::Later => Some(unknown + 1 + policy.later.len()),
        UnknownProcesses::Never => None,
    }
}

/// Parent links inside each tab. Containers stand alone.
struct Tree {
    parent: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
}
impl Tree {
    fn new(processes: &[&Process]) -> Self {
        let domain = |p: &Process| match &p.key {
            VictimKey::Container { id } => (p.tab, id.clone()),
            VictimKey::Guest { target, .. } => (p.tab, target.distro.clone()),
            VictimKey::Local { .. } => (p.tab, String::new()),
        };
        let index: HashMap<_, usize> = processes
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.is_container())
            .map(|(i, p)| ((domain(p), p.pid), i))
            .collect();
        let parent: Vec<Option<usize>> = processes
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let parent = p.parent.filter(|_| !p.is_container() && !p.root)?;
                index
                    .get(&(domain(p), parent))
                    .copied()
                    .filter(|found| *found != i)
            })
            .collect();
        let mut children = vec![Vec::new(); processes.len()];
        for (child, parent) in parent.iter().enumerate() {
            if let Some(parent) = parent {
                children[*parent].push(child);
            }
        }
        Self { parent, children }
    }
    fn ancestors(&self, index: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut next = self.parent[index];
        while let Some(parent) = next.filter(|p| !found.contains(p) && *p != index) {
            found.push(parent);
            next = self.parent[parent];
        }
        found
    }
    fn subtree(&self, index: usize) -> Vec<usize> {
        let mut found = vec![index];
        let mut at = 0;
        while at < found.len() {
            for child in &self.children[found[at]] {
                if !found.contains(child) {
                    found.push(*child);
                }
            }
            at += 1;
        }
        found
    }
}

#[cfg(test)]
#[path = "victims_tests.rs"]
mod tests;
