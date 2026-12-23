use super::*;

const GB: u64 = 1 << 30;

struct Fixture {
    config: ResourceGuardConfig,
    policy: Policy,
    agent: TabId,
    idle_agent: TabId,
    shell: TabId,
    /// Whether `agent` is working.
    busy: bool,
    processes: Vec<Process>,
}
impl Fixture {
    fn new() -> Self {
        let agent = TabId::new();
        let mut fixture = Self {
            config: ResourceGuardConfig::default(),
            policy: Policy::default(),
            agent,
            idle_agent: TabId::new(),
            shell: TabId::new(),
            busy: true,
            processes: Vec::new(),
        };
        fixture.process(agent, 1, None, "bash", true, false);
        fixture.process(agent, 2, Some(1), "pi", false, true);
        fixture.process(agent, 3, Some(2), "node vitest", false, false);
        fixture
    }
    fn process(
        &mut self,
        tab: TabId,
        pid: u32,
        parent: Option<u32>,
        name: &str,
        root: bool,
        agent: bool,
    ) {
        self.processes.push(Process {
            key: VictimKey::Local { tab, pid, birth: 1 },
            tab: Some(tab),
            machine: Machine::Host,
            pid,
            parent,
            name: name.into(),
            command_line: name.into(),
            memory: GB,
            written: None,
            started_ms: 0,
            root,
            protected: agent,
        });
    }
    fn tabs(&self) -> Vec<TabView> {
        let view = |tab, agent, busy| TabView {
            tab,
            machines: vec![Machine::Host],
            agent,
            busy,
        };
        vec![
            view(self.agent, true, self.busy),
            view(self.idle_agent, true, false),
            view(self.shell, false, true),
        ]
    }
    /// One check at `at_s` seconds with `free_gb` of 100 GB memory available.
    fn check(&mut self, at_s: u64, free_gb: u64) -> Outcome {
        let readings = [Reading {
            resource: Resource::Memory {
                machine: Machine::Host,
            },
            total: 100 * GB,
            free: free_gb * GB,
            pressure: false,
        }];
        let tabs = self.tabs();
        self.policy.check(&Check {
            now_ms: at_s * 1000,
            config: &self.config,
            readings: &readings,
            tabs: &tabs,
            processes: &self.processes,
        })
    }
}
/// The message in the shipped wording.
fn said(notice: &Notice) -> String {
    notice.text(&GuardMessages::default())
}
fn kinds(outcome: &Outcome) -> Vec<(TabId, NoticeKind)> {
    outcome.notices.iter().map(|n| (n.tab, n.kind)).collect()
}

#[test]
fn working_agents_hear_each_level_once() {
    let mut f = Fixture::new();
    assert!(f.check(0, 50).notices.is_empty());
    let warned = f.check(5, 12);
    assert_eq!(kinds(&warned), [(f.agent, NoticeKind::Warn)]);
    assert!(said(&warned.notices[0]).starts_with("Memory is at 88% (12 GB free)."));
    assert!(warned.kill.is_none());
    assert!(
        f.check(10, 11).notices.is_empty(),
        "a creeping value is news to nobody"
    );
    assert!(f.check(3_600, 12).notices.is_empty(), "no reminders");
    f.config.kill.enabled = false;
    let critical = f.check(3_605, 2);
    assert_eq!(kinds(&critical), [(f.agent, NoticeKind::Warn)]);
    assert!(said(&critical.notices[0]).starts_with("Memory is at 98% (2 GB free)."));
    assert!(f.check(3_610, 12).notices.is_empty(), "easing to a warning");
    assert!(f.check(3_615, 2).notices.is_empty(), "critical again");
}

#[test]
fn an_agent_that_starts_working_mid_shortage_hears_it_once() {
    let mut f = Fixture::new();
    f.busy = false;
    assert!(f.check(0, 12).notices.is_empty());
    f.busy = true;
    assert_eq!(kinds(&f.check(5, 12)), [(f.agent, NoticeKind::Warn)]);
    assert!(f.check(10, 12).notices.is_empty());
}

#[test]
fn critical_kills_one_victim_at_a_time_and_tells_its_tab() {
    let mut f = Fixture::new();
    f.check(0, 50);
    let outcome = f.check(5, 2);
    let order = outcome.kill.expect("a kill");
    assert_eq!(order.victim.display_id, "3", "never pi or the shell");
    assert_eq!(order.notices.len(), 1);
    assert_eq!(order.notices[0].tab, f.agent);
    assert!(said(&order.notices[0])
        .starts_with("I killed your process node vitest (pid 3, 1 GB freed)"));
    assert!(f.check(7, 2).kill.is_none(), "waits after a kill");
    assert!(f.check(10, 2).kill.is_some());
    f.config.kill.enabled = false;
    assert!(f.check(20, 2).kill.is_none());
}

#[test]
fn all_clear_goes_to_warned_tabs_once_the_clear_threshold_is_reached() {
    let mut f = Fixture::new();
    f.check(0, 12);
    assert!(f.check(5, 18).notices.is_empty(), "still under clear");
    let clear = f.check(10, 25);
    assert_eq!(kinds(&clear), [(f.agent, NoticeKind::Clear)]);
    assert!(said(&clear.notices[0]).starts_with("Memory is back to normal (25 GB free)."));
    assert!(
        f.check(15, 12).notices.len() == 1,
        "a new shortage warns again"
    );
}

#[test]
fn an_idle_agent_hears_nothing() {
    let mut f = Fixture::new();
    f.busy = false;
    assert!(f.check(0, 12).notices.is_empty(), "no warning");
    let order = f.check(5, 2).kill.expect("a kill");
    assert!(order.notices.is_empty(), "no kill notice");
    f.busy = true;
    f.check(10, 12);
    f.busy = false;
    assert!(order.notices.is_empty(), "no kill notice");
    assert!(f.check(620, 50).notices.is_empty(), "no all-clear");
}

#[test]
fn a_kill_without_a_known_tab_tells_every_working_agent() {
    let mut f = Fixture::new();
    f.processes.retain(|p| p.root || p.protected);
    f.processes.push(Process {
        key: VictimKey::Container {
            id: "c0ffee".repeat(2),
        },
        tab: None,
        machine: Machine::Host,
        pid: 0,
        parent: None,
        name: "web".into(),
        command_line: "node:22 node server.js".into(),
        memory: 3 * GB,
        written: None,
        started_ms: 0,
        root: false,
        protected: false,
    });
    let order = f.check(0, 2).kill.expect("the container");
    assert_eq!(order.victim.display_id, "c0ffeec0ffee");
    let tabs: Vec<_> = order.notices.iter().map(|n| n.tab).collect();
    assert_eq!(tabs, [f.agent], "working agents only, never the shell tab");
}

#[test]
fn a_failed_kill_is_not_retried_until_the_next_shortage() {
    let mut f = Fixture::new();
    let first = f.check(0, 2).kill.unwrap();
    f.policy.kill_failed(first.victim.key);
    assert!(f.check(10, 2).kill.is_none());
    f.check(20, 50);
    assert!(f.check(30, 2).kill.is_some());
}

/// Applies `change` to the settings while the guard runs.
fn change(f: &mut Fixture, change: impl FnOnce(&mut ResourceGuardConfig)) {
    let before = f.config.clone();
    change(&mut f.config);
    f.policy.reconfigure(&before, &f.config);
}

#[test]
fn a_reworded_warning_reaches_agents_during_the_shortage() {
    let mut f = Fixture::new();
    f.check(0, 12);
    change(&mut f, |config| {
        config.messages.warn = "Clean up, then keep working.".into()
    });
    let again = f.check(5, 12);
    assert_eq!(kinds(&again), [(f.agent, NoticeKind::Warn)]);
    assert_eq!(
        again.notices[0].text(&f.config.messages),
        "Clean up, then keep working."
    );
    assert!(f.check(10, 12).notices.is_empty(), "once");
    // Other settings are no news, and the all-clear is still owed.
    change(&mut f, |config| config.kill.wait_after_kill_seconds = 9);
    assert!(f.check(15, 12).notices.is_empty());
    assert_eq!(kinds(&f.check(20, 25)), [(f.agent, NoticeKind::Clear)]);
}

#[test]
fn new_thresholds_that_end_a_shortage_send_the_all_clear() {
    let mut f = Fixture::new();
    f.check(0, 12);
    change(&mut f, |config| {
        config.memory.warn_below_available = shellfox_core::Threshold::Percent(8.0)
    });
    // 12% is under the clear threshold, but was never low by the new settings.
    assert_eq!(kinds(&f.check(5, 12)), [(f.agent, NoticeKind::Clear)]);
    assert!(f.check(10, 12).notices.is_empty());
}
