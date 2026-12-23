//! The guard's own thread: measures, decides and kills every check interval,
//! and hands messages and status to the service owner, which types them.
use super::capture::{capture_local, Captured, TabInput};
use super::containers::Containers;
use super::host::{auto_paths, HostProbe};
use super::model::{Level, Machine, Process, Reading, Resource, TabView, VictimKey};
use super::policy::{Check, KillOrder, Notice, Policy};
use shellfox_core::{format_size, ResourceGuardConfig, SettingsProcessRule, TabId};
use shellfox_terminal::inspection::RawProcessIdentity;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Input {
    pub config: Arc<ResourceGuardConfig>,
    pub rules: Vec<SettingsProcessRule>,
    pub tabs: Vec<TabInput>,
    pub data_dir: PathBuf,
}
/// A resource's latest reading and level.
#[derive(Clone, Debug)]
pub struct ResourceLevel {
    pub resource: Resource,
    pub level: Level,
    pub free: u64,
    pub total: u64,
}
/// What one check produced.
pub struct Report {
    /// When the check started, in ms since the Unix epoch.
    pub started_ms: u64,
    pub notices: Vec<Notice>,
    pub log: Vec<String>,
    pub resources: Vec<ResourceLevel>,
    /// Tabs where an enabled agent rule matched a process in this check.
    pub agents: HashSet<TabId>,
}

/// What the thread does after its current check.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    /// Waits for the check interval.
    Wait,
    /// Checks again at once: the settings changed.
    Check,
    Stop,
}
type Signal = Arc<(Mutex<Next>, Condvar)>;
pub struct Worker {
    input: Arc<Mutex<Input>>,
    reports: mpsc::Receiver<Report>,
    signal: Signal,
}
impl Worker {
    pub fn start(input: Input, wake: Option<shellfox_runtime::EventWake>) -> std::io::Result<Self> {
        let input = Arc::new(Mutex::new(input));
        let (sender, reports) = mpsc::channel();
        let signal: Signal = Arc::new((Mutex::new(Next::Wait), Condvar::new()));
        let (shared, signalled) = (Arc::clone(&input), Arc::clone(&signal));
        std::thread::Builder::new()
            .name("shellfox-resource-guard".into())
            .spawn(move || run(&shared, &sender, &signalled, wake))?;
        Ok(Self {
            input,
            reports,
            signal,
        })
    }
    /// Applies changed settings now, keeping the levels and who was warned.
    pub fn reconfigure(&self, config: Arc<ResourceGuardConfig>) {
        self.update(|input| input.config = config);
        self.signal(Next::Check);
    }
    fn signal(&self, next: Next) {
        let (state, changed) = &*self.signal;
        if let Ok(mut state) = state.lock() {
            *state = next;
        }
        changed.notify_all();
    }
    pub fn update(&self, change: impl FnOnce(&mut Input)) {
        if let Ok(mut input) = self.input.lock() {
            change(&mut input);
        }
    }
    pub fn reports(&self) -> Vec<Report> {
        self.reports.try_iter().collect()
    }
}
impl Drop for Worker {
    /// The thread ends after its current check; the owner never waits for it.
    fn drop(&mut self) {
        self.signal(Next::Stop);
    }
}

fn run(
    input: &Mutex<Input>,
    sender: &mpsc::Sender<Report>,
    signal: &Signal,
    wake: Option<shellfox_runtime::EventWake>,
) {
    let started = Instant::now();
    let mut check = Checker::default();
    loop {
        let Ok(input) = input.lock().map(|input| input.clone()) else {
            return;
        };
        let now_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let started_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        let mut report = check.run(&input, now_ms);
        report.started_ms = started_ms;
        if sender.send(report).is_err() {
            return;
        }
        if let Some(wake) = &wake {
            wake();
        }
        let interval = Duration::from_secs(input.config.check_interval_seconds.into());
        let (state, changed) = &**signal;
        let Ok(next) = state.lock() else {
            return;
        };
        let waited = changed.wait_timeout_while(next, interval, |next| *next == Next::Wait);
        let Ok((mut next, _)) = waited else {
            return;
        };
        if *next == Next::Stop {
            return;
        }
        *next = Next::Wait;
    }
}

#[derive(Default)]
struct Checker {
    /// The settings of the last check.
    config: Option<Arc<ResourceGuardConfig>>,
    policy: Policy,
    host: Option<HostProbe>,
    containers: Containers,
}
impl Checker {
    fn run(&mut self, input: &Input, now_ms: u64) -> Report {
        let config = &input.config;
        if let Some(before) = self.config.replace(Arc::clone(config)) {
            if !Arc::ptr_eq(&before, config) {
                self.policy.reconfigure(&before, config);
            }
        }
        let host = self.host.get_or_insert_with(HostProbe::new);
        let mut log = Vec::new();
        let mut readings = vec![host.memory()];
        let mut paths: Vec<PathBuf> = config.disk.paths.paths.iter().map(PathBuf::from).collect();
        if config.disk.paths.auto {
            paths.extend(auto_paths(&input.data_dir));
            paths.extend(input.tabs.iter().filter_map(|t| t.cwd.clone()));
            #[cfg(windows)]
            if config.wsl.enabled {
                paths.extend(super::wsl::disk_folders());
            }
        }
        readings.extend(host.disks(&paths));
        let mut captured = Captured::default();
        capture_local(&input.tabs, &input.rules, &mut captured);
        let containers = config
            .containers
            .enabled
            .then(|| {
                self.containers
                    .sample(now_ms, &input.tabs, &mut captured, &mut readings, &mut log)
            })
            .flatten();
        #[cfg(windows)]
        if config.wsl.enabled {
            sample_wsl(
                input,
                containers == Some(Machine::Wsl),
                &mut readings,
                &mut captured,
            );
        }
        #[cfg(not(windows))]
        let _ = containers;
        let tabs = views(input, &captured);
        let outcome = self.policy.check(&Check {
            now_ms,
            config,
            readings: &readings,
            tabs: &tabs,
            processes: &captured.processes,
        });
        log.extend(outcome.log);
        let mut notices = outcome.notices;
        if let Some(order) = outcome.kill {
            if self.kill(&order, input) {
                log.push(format!(
                    "{}: killed {} ({}), {} freed.",
                    order.resource.label(),
                    order.victim.name,
                    order.victim.display_id,
                    format_size(order.victim.memory)
                ));
                notices.extend(order.notices);
            } else {
                log.push(format!(
                    "{}: could not kill {} ({}).",
                    order.resource.label(),
                    order.victim.name,
                    order.victim.display_id
                ));
                self.policy.kill_failed(order.victim.key);
            }
        }
        Report {
            started_ms: 0,
            notices,
            log,
            resources: levels(&self.policy, &readings),
            agents: captured.agents,
        }
    }
    /// Kills the victim's subtree, deepest first. True if anything died.
    fn kill(&self, order: &KillOrder, input: &Input) -> bool {
        let members: Vec<&VictimKey> = order.victim.members.iter().rev().collect();
        if let VictimKey::Container { id } = &order.victim.key {
            return self.containers.stop(id);
        }
        let mut killed = 0;
        for tab in &input.tabs {
            let targets: Vec<RawProcessIdentity> = members
                .iter()
                .filter_map(|member| match member {
                    VictimKey::Local {
                        tab: owner,
                        pid,
                        birth,
                    } if *owner == tab.tab => Some(RawProcessIdentity {
                        pid: *pid,
                        birth: *birth,
                    }),
                    _ => None,
                })
                .collect();
            if let (false, Some(capability)) = (targets.is_empty(), &tab.capability) {
                killed += capability.terminate(&targets).map_or(0, |done| done.len());
            }
        }
        #[cfg(windows)]
        {
            let guest: Vec<VictimKey> = members.into_iter().cloned().collect();
            killed += super::wsl::kill(&guest);
        }
        killed > 0
    }
}

#[cfg(windows)]
fn sample_wsl(
    input: &Input,
    containers: bool,
    readings: &mut Vec<Reading>,
    captured: &mut Captured,
) {
    let wsl_tabs: Vec<_> = input.tabs.iter().filter_map(|t| t.wsl.clone()).collect();
    let running = !captured.nested_wsl.is_empty() || containers;
    if wsl_tabs.is_empty() && !running {
        return;
    }
    let targets = super::wsl::targets(wsl_tabs.into_iter(), running);
    let markers = input
        .tabs
        .iter()
        .map(|t| (t.tab.to_string(), t.tab))
        .collect();
    super::wsl::sample(&targets, &markers, &input.rules, readings, captured);
}

fn views(input: &Input, captured: &Captured) -> Vec<TabView> {
    input
        .tabs
        .iter()
        .map(|tab| {
            let mut machines = vec![Machine::Host];
            if tab.wsl.is_some() || captured.nested_wsl.contains(&tab.tab) {
                machines.push(Machine::Wsl);
            }
            let containers =
                |p: &Process| p.tab == Some(tab.tab) && p.machine == Machine::ContainerVm;
            if captured.processes.iter().any(containers) {
                machines.push(Machine::ContainerVm);
            }
            TabView {
                tab: tab.tab,
                machines,
                agent: captured.agents.contains(&tab.tab),
                busy: tab.busy,
            }
        })
        .collect()
}
fn levels(policy: &Policy, readings: &[Reading]) -> Vec<ResourceLevel> {
    readings
        .iter()
        .map(|reading| ResourceLevel {
            resource: reading.resource.clone(),
            level: policy
                .levels()
                .find(|(resource, _)| **resource == reading.resource)
                .map_or(Level::Normal, |(_, level)| level),
            free: reading.free,
            total: reading.total,
        })
        .collect()
}
