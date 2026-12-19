//! One check: levels, warnings, the next kill and all-clear messages. Pure, so
//! the worker measures and kills while this decides.
use super::history::History;
use super::levels::LevelState;
use super::model::{Level, Machine, Process, Reading, Resource, TabView, VictimKey};
use super::victims::{Choice, Victim};
use shellfox_core::{format_size, GuardMessages, ResourceGuardConfig, TabId};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Warn,
    Killed,
    Clear,
}
/// A message for one tab, without the prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub tab: TabId,
    pub resource: Resource,
    pub kind: NoticeKind,
    pub body: String,
}
/// A kill to make. `notices` go out only once it worked.
#[derive(Debug)]
pub struct KillOrder {
    pub resource: Resource,
    pub victim: Victim,
    pub notices: Vec<Notice>,
}
#[derive(Debug, Default)]
pub struct Outcome {
    pub notices: Vec<Notice>,
    pub kill: Option<KillOrder>,
    pub log: Vec<String>,
}
pub struct Check<'a> {
    pub now_ms: u64,
    pub config: &'a ResourceGuardConfig,
    pub readings: &'a [Reading],
    pub tabs: &'a [TabView],
    pub processes: &'a [Process],
}

#[derive(Default)]
struct Track {
    state: LevelState,
    /// When each tab was last warned.
    warned: HashMap<TabId, u64>,
    /// Tabs that were warned or lost a process, owed an all-clear.
    affected: HashSet<TabId>,
    quiet: bool,
}

#[derive(Default)]
pub struct Policy {
    tracks: HashMap<Resource, Track>,
    history: History,
    last_kill_ms: HashMap<Machine, u64>,
    skip: HashSet<VictimKey>,
}
impl Policy {
    pub fn levels(&self) -> impl Iterator<Item = (&Resource, Level)> {
        self.tracks.iter().map(|(r, t)| (r, t.state.level))
    }
    /// A kill that failed: that victim isn't picked again while the shortage lasts.
    pub fn kill_failed(&mut self, key: VictimKey) {
        self.skip.insert(key);
    }
    pub fn check(&mut self, check: &Check) -> Outcome {
        let config = check.config;
        let window = u64::from(config.kill.growth_window_seconds) * 1000;
        self.history.record(check.processes, check.now_ms, window);
        self.tracks
            .retain(|resource, _| check.readings.iter().any(|r| r.resource == *resource));
        let mut outcome = Outcome::default();
        for reading in check.readings {
            let resource = &reading.resource;
            let (bands, minutes) = match resource {
                Resource::Memory { .. } => (config.memory.bands(reading.total), 0),
                Resource::Disk { .. } => (
                    config.disk.bands(reading.total),
                    config.disk.warn_minutes_to_full,
                ),
            };
            let track = self.tracks.entry(resource.clone()).or_default();
            let before = track.state.level;
            let level = track.state.update(reading, bands, minutes, check.now_ms);
            let free = format_size(reading.free);
            if level != before {
                outcome.log.push(format!(
                    "{}: {} ({free} free of {})",
                    resource.label(),
                    match level {
                        Level::Normal => "normal",
                        Level::Warn => "warning",
                        Level::Critical => "critical",
                    },
                    format_size(reading.total)
                ));
            }
            if level == Level::Normal {
                if before != Level::Normal {
                    let body = GuardMessages::fill(
                        &config.messages.clear,
                        &[("resource", resource.label()), ("free", free)],
                    );
                    for tab in check.tabs.iter().filter(|t| t.agent) {
                        if track.affected.contains(&tab.tab) {
                            outcome.notices.push(notice(
                                tab.tab,
                                resource,
                                NoticeKind::Clear,
                                &body,
                            ));
                        }
                    }
                    *track = Track {
                        state: std::mem::take(&mut track.state),
                        ..Track::default()
                    };
                }
                continue;
            }
            let body = GuardMessages::fill(
                &config.messages.warn,
                &[
                    ("resource", resource.label()),
                    ("used_pct", reading.used_percent().to_string()),
                    ("free", free),
                ],
            );
            let repeat = u64::from(config.messages.repeat_after_minutes) * 60_000;
            for tab in warn_targets(check.tabs, resource.machine()) {
                let due = track
                    .warned
                    .get(&tab)
                    .is_none_or(|at| check.now_ms.saturating_sub(*at) >= repeat);
                if due {
                    track.warned.insert(tab, check.now_ms);
                    track.affected.insert(tab);
                    outcome
                        .notices
                        .push(notice(tab, resource, NoticeKind::Warn, &body));
                }
            }
            if level == Level::Critical && config.kill.enabled && outcome.kill.is_none() {
                self.plan_kill(check, reading, &mut outcome);
            }
        }
        // A victim whose kill failed is tried again in the next shortage.
        if self.tracks.values().all(|t| t.state.level == Level::Normal) {
            self.skip.clear();
        }
        outcome
    }
    fn plan_kill(&mut self, check: &Check, reading: &Reading, outcome: &mut Outcome) {
        let resource = &reading.resource;
        let machine = resource.machine();
        let wait = u64::from(check.config.kill.wait_after_kill_seconds) * 1000;
        if self
            .last_kill_ms
            .get(&machine)
            .is_some_and(|at| check.now_ms < at.saturating_add(wait))
        {
            return;
        }
        let choice = Choice {
            policy: &check.config.kill,
            history: &self.history,
            machine,
            machine_total: reading.total,
            skip: &self.skip,
        };
        let victims = if resource.is_memory() {
            choice.for_memory(check.processes)
        } else {
            choice.for_disk(check.processes)
        };
        let Some(track) = self.tracks.get_mut(resource) else {
            return;
        };
        let Some(victim) = victims.into_iter().next() else {
            if !track.quiet {
                track.quiet = true;
                outcome.log.push(format!(
                    "{}: critical, but no process started from Shellfox can be killed.",
                    resource.label()
                ));
            }
            return;
        };
        track.quiet = false;
        if resource.is_memory() {
            let ours: u64 = check
                .processes
                .iter()
                .filter(|p| p.machine == machine)
                .map(|p| p.memory)
                .sum();
            let used = reading.total.saturating_sub(reading.free);
            if ours < used / 2 {
                outcome.log.push(format!(
                    "{}: most of the {} in use is outside Shellfox terminals.",
                    resource.label(),
                    format_size(used)
                ));
            }
        }
        let body = GuardMessages::fill(
            &check.config.messages.killed,
            &[
                ("process", victim.name.clone()),
                ("pid", victim.display_id.clone()),
                ("freed", format_size(victim.memory)),
                ("resource", resource.label()),
            ],
        );
        // A container nobody could be tied to: every working agent hears of it.
        let tabs: Vec<TabId> = match victim.tab {
            Some(tab) => check
                .tabs
                .iter()
                .filter(|t| t.tab == tab && t.agent)
                .map(|t| t.tab)
                .collect(),
            None => check
                .tabs
                .iter()
                .filter(|t| t.agent && t.busy)
                .map(|t| t.tab)
                .collect(),
        };
        track.affected.extend(tabs.iter().copied());
        self.last_kill_ms.insert(machine, check.now_ms);
        outcome.kill = Some(KillOrder {
            resource: resource.clone(),
            notices: tabs
                .into_iter()
                .map(|tab| notice(tab, resource, NoticeKind::Killed, &body))
                .collect(),
            victim,
        });
    }
}
/// Working agent tabs on `machine`. Nobody is tied to a container VM's
/// containers for sure, so its warnings reach every working agent.
fn warn_targets(tabs: &[TabView], machine: Machine) -> Vec<TabId> {
    let working = |t: &&TabView| t.agent && t.busy;
    let on: Vec<TabId> = tabs
        .iter()
        .filter(working)
        .filter(|t| t.on(machine))
        .map(|t| t.tab)
        .collect();
    if on.is_empty() && machine == Machine::ContainerVm {
        return tabs.iter().filter(working).map(|t| t.tab).collect();
    }
    on
}
fn notice(tab: TabId, resource: &Resource, kind: NoticeKind, body: &str) -> Notice {
    Notice {
        tab,
        resource: resource.clone(),
        kind,
        body: body.to_owned(),
    }
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
