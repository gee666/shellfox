//! What one guard check sees: readings, tabs and the processes and containers
//! that could be killed.
use serde::{Deserialize, Serialize};
use shellfox_core::TabId;

/// A machine with its own memory: this host, the WSL2 VM on Windows, or the VM
/// Docker Desktop or Podman runs containers in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Machine {
    Host,
    Wsl,
    ContainerVm,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Resource {
    Memory { machine: Machine },
    Disk { machine: Machine, path: String },
}
impl Resource {
    pub fn machine(&self) -> Machine {
        match self {
            Self::Memory { machine } | Self::Disk { machine, .. } => *machine,
        }
    }
    pub fn is_memory(&self) -> bool {
        matches!(self, Self::Memory { .. })
    }
    /// The `{resource}` of a message, such as "Memory" or "WSL disk /".
    pub fn label(&self) -> String {
        let (machine, what) = match self {
            Self::Memory { machine } => (*machine, "memory".to_owned()),
            Self::Disk { machine, path } => (*machine, format!("disk {path}")),
        };
        match machine {
            Machine::Host => {
                let mut chars = what.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(chars).collect()
                })
            }
            Machine::Wsl => format!("WSL {what}"),
            Machine::ContainerVm => format!("Container VM {what}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Normal,
    Warn,
    Critical,
}

/// One measurement: total and available (memory) or free (disk) bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub resource: Resource,
    pub total: u64,
    pub free: u64,
    /// The OS reports pressure (Linux PSI, macOS pressure level) before the
    /// thresholds are reached.
    pub pressure: bool,
}
impl Reading {
    pub fn used_percent(&self) -> u64 {
        if self.total == 0 {
            return 0;
        }
        let used = self.total.saturating_sub(self.free) as f64;
        (used * 100.0 / self.total as f64).round() as u64
    }
}

/// How a kill reaches a victim, and the identity it must still have then.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VictimKey {
    /// A process in a local tab's ownership boundary.
    Local {
        tab: TabId,
        pid: u32,
        birth: u64,
    },
    /// A process in a WSL distribution, carrying the tab's marker. Only
    /// Windows has WSL; the victim rules still cover it everywhere.
    #[cfg_attr(not(windows), allow(dead_code))]
    Guest {
        target: GuestTarget,
        pid: u32,
        ticks: u64,
        marker: String,
    },
    Container {
        id: String,
    },
}

/// The WSL distribution and account a guest process runs as.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GuestTarget {
    pub distro: String,
    pub account: Option<String>,
}

/// A process or container seen in this check.
#[derive(Clone, Debug)]
pub struct Process {
    pub key: VictimKey,
    /// The tab it was started from; None for a container nobody could be tied to.
    pub tab: Option<TabId>,
    pub machine: Machine,
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub command_line: String,
    pub memory: u64,
    /// Bytes written since it started, where the OS reports it.
    pub written: Option<u64>,
    pub started_ms: u64,
    /// The tab's shell, which is never killed.
    pub root: bool,
    /// Never killed: an enabled Settings > Agents rule matches it, or it
    /// couldn't be read well enough to tell.
    pub protected: bool,
}
impl Process {
    pub fn is_container(&self) -> bool {
        matches!(self.key, VictimKey::Container { .. })
    }
    /// The `{pid}` of a killed message: a process ID or a short container ID.
    pub fn display_id(&self) -> String {
        match &self.key {
            VictimKey::Container { id } => id.chars().take(12).collect(),
            _ => self.pid.to_string(),
        }
    }
}

/// A tab the guard may type into.
#[derive(Clone, Debug)]
pub struct TabView {
    pub tab: TabId,
    /// The machines whose processes this tab starts: the host, and the WSL VM
    /// for a WSL tab or a Windows tab running `wsl`.
    pub machines: Vec<Machine>,
    /// An enabled agent rule matches one of its processes.
    pub agent: bool,
    /// Its terminal is working: the tab's dot flashes green.
    pub busy: bool,
}
impl TabView {
    /// An agent at work, the only kind of tab the guard types into.
    pub fn working(&self) -> bool {
        self.agent && self.busy
    }
    pub fn on(&self, machine: Machine) -> bool {
        // Host memory and disk run out for every tab, WSL ones included.
        machine == Machine::Host || self.machines.contains(&machine)
    }
}
