//! The resource guard: when memory or disk runs short it warns the agents in
//! Shellfox terminals, and when it gets critical it kills the least important
//! process or container they started. Off by default; while off, no thread runs.
//!
//! A worker thread measures, decides and kills (worker.rs). The owner thread
//! feeds it the tabs and types its messages into agent terminals without a
//! controller lease, so no client loses control (this file and outbox.rs).
mod capture;
mod containers;
mod docker;
pub(crate) mod draft;
mod history;
mod host;
mod levels;
mod model;
mod outbox;
mod policy;
mod status;
mod victims;
mod worker;
#[cfg(windows)]
mod wsl;

use crate::Service;
use capture::TabInput;
pub use model::Level;
use outbox::{Outbox, Step, TabState};
use shellfox_core::{GuardMessages, ResourceGuardConfig, ResourceGuardSettings, TabId};
pub use status::{GuardLogLine, GuardResource, HeldNotice, ResourceGuardStatus};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often the owner re-reads the settings and the tabs.
const REFRESH: Duration = Duration::from_secs(1);
/// A terminal that printed within this long counts as working.
const WORKING_MS: u64 = 30_000;

#[derive(Default)]
pub(crate) struct ResourceGuard {
    worker: Option<worker::Worker>,
    /// The settings the worker runs with.
    running: Option<ResourceGuardSettings>,
    messages: GuardMessages,
    next_refresh: Option<Instant>,
    /// The metadata revision the settings were last read at.
    revision: Option<u64>,
    outbox: Outbox,
    book: status::StatusBook,
    agents: HashSet<TabId>,
    /// When the latest check started, in activity-clock ms.
    checked_ms: u64,
}

impl Service {
    pub(crate) fn pump_resource_guard(&mut self) {
        let now = Instant::now();
        // While off, only a settings change (a new metadata revision) is read.
        let revision = self.host.revision();
        let changed = self.guard.revision != Some(revision);
        if (changed || self.guard.worker.is_some())
            && self.guard.next_refresh.is_none_or(|at| now >= at)
        {
            self.guard.next_refresh = Some(now + REFRESH);
            self.guard.revision = Some(revision);
            self.refresh_resource_guard();
        }
        let Some(worker) = &self.guard.worker else {
            return;
        };
        for report in worker.reports() {
            let guard = &mut self.guard;
            report.log.into_iter().for_each(|line| guard.book.log(line));
            guard.book.resources(&report.resources);
            guard.agents = report.agents;
            guard.checked_ms = report.started_ms;
            guard.outbox.push(report.notices);
        }
        self.deliver_resource_guard_notices();
    }
    pub(crate) fn resource_guard_status(&self) -> ResourceGuardStatus {
        if self.guard.worker.is_none() {
            return ResourceGuardStatus::default();
        }
        let messages = &self.guard.messages;
        self.guard
            .book
            .status(self.guard.outbox.held(|bodies| messages.line(bodies)))
    }
    fn refresh_resource_guard(&mut self) {
        let Ok(settings) = self.host.global_settings() else {
            return;
        };
        let wanted = settings.resource_guard;
        if !wanted.enabled || self.stopping {
            if self.guard.worker.is_some() {
                self.guard = ResourceGuard {
                    revision: self.guard.revision,
                    ..ResourceGuard::default()
                };
            }
            return;
        }
        if self.guard.running.as_ref() != Some(&wanted) || self.guard.worker.is_none() {
            let config = wanted.parsed().unwrap_or_else(|error| {
                self.guard
                    .book
                    .log(format!("Invalid config, using the default: {error}"));
                ResourceGuardConfig::default()
            });
            self.guard.messages = config.messages.clone();
            self.guard.outbox.clear();
            let input = worker::Input {
                config: Arc::new(config),
                rules: Vec::new(),
                tabs: Vec::new(),
                data_dir: self.directory.clone(),
            };
            // A restart ends the old thread after its current check.
            self.guard.worker = None;
            match worker::Worker::start(input, self.event_wake.clone()) {
                Ok(worker) => self.guard.worker = Some(worker),
                Err(error) => self.guard.book.log(format!("Could not start: {error}")),
            }
            self.guard.running = Some(wanted);
        }
        let tabs = self.resource_guard_tabs();
        if let Some(worker) = &self.guard.worker {
            worker.update(|input| {
                input.rules = settings.process_rules;
                input.tabs = tabs;
            });
        }
    }
    fn resource_guard_tabs(&self) -> Vec<TabInput> {
        let now = self.activity.now_ms().unwrap_or(0);
        let folders: std::collections::HashMap<TabId, String> = self
            .host
            .snapshot()
            .map(|snapshot| {
                snapshot
                    .sessions
                    .iter()
                    .flat_map(|session| session.tabs.iter())
                    .map(|tab| (tab.id, tab.cwd.clone()))
                    .collect()
            })
            .unwrap_or_default();
        self.terminals
            .iter()
            .map(|(tab, terminal)| {
                let identity = terminal.runtime.identity();
                let sink = self.activity.owner.live_output_sink(identity);
                let busy = sink.as_ref().is_some_and(|sink| {
                    sink.status().0
                        || sink
                            .last_meaningful_output_ms()
                            .is_some_and(|at| now.saturating_sub(at) < WORKING_MS)
                });
                let wsl = match self.activity.owner.guest_target(identity) {
                    Some(crate::activity::integration::GuestTarget::Tab { distro, account }) => {
                        Some(model::GuestTarget {
                            distro: distro.distro().to_owned(),
                            account: Some(account.clone()),
                        })
                    }
                    _ => None,
                };
                TabInput {
                    tab: *tab,
                    capability: terminal.runtime.inspection_capability(),
                    wsl,
                    busy,
                    cwd: folders.get(tab).map(std::path::PathBuf::from),
                }
            })
            .collect()
    }
    fn deliver_resource_guard_notices(&mut self) {
        let Ok(now) = self.activity.now_ms() else {
            return;
        };
        let guard = &mut self.guard;
        let hold = guard.messages.hold_while_user_typing;
        let (agents, terminals, owner) = (&guard.agents, &self.terminals, &self.activity.owner);
        let messages = &guard.messages;
        let steps = guard.outbox.due(
            now,
            hold,
            guard.checked_ms,
            |tab| TabState {
                agent: agents.contains(&tab) && terminals.contains_key(&tab),
                draft: terminals
                    .get(&tab)
                    .and_then(|t| owner.live_output_sink(t.runtime.identity()))
                    .and_then(|sink| sink.draft()),
            },
            |bodies| messages.line(bodies),
        );
        for step in steps {
            let (tab, bytes) = match step {
                Step::Type(tab, text) => {
                    let short: String = text.chars().take(90).collect();
                    let id: String = tab.to_string().chars().take(8).collect();
                    self.guard.book.log(format!("Typed into tab {id}: {short}"));
                    (tab, text.into_bytes())
                }
                Step::Enter(tab) => (tab, b"\r".to_vec()),
            };
            let typed = self.call(tab, shellfox_runtime::Command::HostInput { bytes });
            if let Err(error) = typed {
                self.guard.outbox.forget(tab);
                self.guard
                    .book
                    .log(format!("Could not type into a terminal: {error}"));
            }
        }
    }
}

#[cfg(test)]
#[path = "resource_guard/service_tests.rs"]
mod service_tests;
