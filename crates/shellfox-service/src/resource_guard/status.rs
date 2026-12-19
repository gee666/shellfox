//! What the desktop and CLI show: each resource's level, a short log and the
//! messages held back while a user types.
use super::model::Level;
use super::worker::ResourceLevel;
use serde::{Deserialize, Serialize};
use shellfox_core::TabId;
use std::collections::VecDeque;

const MAX_LOG: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceGuardStatus {
    pub enabled: bool,
    pub resources: Vec<GuardResource>,
    /// Oldest first.
    pub log: Vec<GuardLogLine>,
    pub held: Vec<HeldNotice>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GuardResource {
    /// "Memory", "Disk C:\", "WSL memory"...
    pub label: String,
    pub level: Level,
    pub free: u64,
    pub total: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GuardLogLine {
    /// RFC 3339 UTC.
    pub at: String,
    pub text: String,
}
/// A message waiting until the user submits or clears what they are typing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeldNotice {
    pub tab_id: TabId,
    pub text: String,
}
impl ResourceGuardStatus {
    /// The highest level of any resource.
    pub fn level(&self) -> Level {
        self.resources
            .iter()
            .map(|r| r.level)
            .max()
            .unwrap_or(Level::Normal)
    }
}

#[derive(Default)]
pub struct StatusBook {
    resources: Vec<GuardResource>,
    log: VecDeque<GuardLogLine>,
}
impl StatusBook {
    pub fn resources(&mut self, levels: &[ResourceLevel]) {
        self.resources = levels
            .iter()
            .map(|r| GuardResource {
                label: r.resource.label(),
                level: r.level,
                free: r.free,
                total: r.total,
            })
            .collect();
    }
    /// Keeps the line for the UI and writes it to the host log.
    pub fn log(&mut self, text: String) {
        eprintln!("Shellfox host: resource guard: {text}");
        if self.log.len() == MAX_LOG {
            self.log.pop_front();
        }
        self.log.push_back(GuardLogLine {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            text,
        });
    }
    pub fn status(&self, held: Vec<HeldNotice>) -> ResourceGuardStatus {
        ResourceGuardStatus {
            enabled: true,
            resources: self.resources.clone(),
            log: self.log.iter().cloned().collect(),
            held,
        }
    }
}
