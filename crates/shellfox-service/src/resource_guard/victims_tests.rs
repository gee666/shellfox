use super::*;
use crate::resource_guard::model::GuestTarget;
use shellfox_core::ResourceGuardConfig;

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

struct Fixture {
    tab: TabId,
    processes: Vec<Process>,
    history: History,
    policy: KillPolicy,
}
impl Fixture {
    fn new() -> Self {
        let mut fixture = Self {
            tab: TabId::new(),
            processes: Vec::new(),
            history: History::default(),
            policy: ResourceGuardConfig::default().kill,
        };
        fixture.add(1, None, "bash", "bash", GB / 10);
        fixture.processes[0].root = true;
        fixture
    }
    fn add(&mut self, pid: u32, parent: Option<u32>, name: &str, command: &str, memory: u64) {
        self.processes.push(Process {
            key: VictimKey::Local {
                tab: self.tab,
                pid,
                birth: u64::from(pid),
            },
            tab: Some(self.tab),
            machine: Machine::Host,
            pid,
            parent,
            name: name.into(),
            command_line: command.into(),
            memory,
            written: None,
            started_ms: u64::from(pid),
            root: false,
            protected: false,
        });
    }
    fn get(&mut self, pid: u32) -> &mut Process {
        self.processes.iter_mut().find(|p| p.pid == pid).unwrap()
    }
    /// Records the current values as a check `at_ms`.
    fn sample(&mut self, at_ms: u64) {
        self.history.record(&self.processes, at_ms, 120_000);
    }
    fn memory_order(&self) -> Vec<u32> {
        let skip = HashSet::new();
        let choice = Choice {
            policy: &self.policy,
            history: &self.history,
            machine: Machine::Host,
            machine_total: 16 * GB,
            skip: &skip,
        };
        choice
            .for_memory(&self.processes)
            .iter()
            .map(|v| match v.key {
                VictimKey::Local { pid, .. } | VictimKey::Guest { pid, .. } => pid,
                VictimKey::Container { .. } => 0,
            })
            .collect()
    }
}

#[test]
fn shells_agents_never_entries_and_their_ancestors_are_never_victims() {
    let mut f = Fixture::new();
    f.add(2, Some(1), "node", "node /usr/bin/pi", 300 * MB);
    f.get(2).protected = true;
    f.add(3, Some(2), "node", "node vitest run", 900 * MB);
    f.add(4, Some(1), "sudo", "sudo -u x", MB);
    f.add(5, Some(4), "sshd", "sshd -D", MB);
    f.add(6, Some(1), "Shellfox.exe", "Shellfox.exe", MB);
    f.add(7, Some(1), "dockerd", "dockerd", MB);
    f.sample(0);
    // vitest only: pi, bash, sudo (above sshd), sshd, Shellfox and dockerd stay.
    assert_eq!(f.memory_order(), [3]);
}

#[test]
fn stable_processes_go_first_then_unknown_then_later_by_size_and_age() {
    let mut f = Fixture::new();
    f.add(2, Some(1), "postgres", "postgres -D /data", 2 * GB);
    f.add(3, Some(1), "cargo", "cargo build", GB);
    f.add(4, Some(1), "python", "python serve.py", 500 * MB);
    f.add(5, Some(1), "python", "python other.py", 500 * MB);
    f.add(6, Some(1), "node", "node vitest run", 100 * MB);
    f.add(7, Some(1), "chrome.exe", "chrome.exe --headless", 50 * MB);
    f.sample(0);
    f.sample(60_000);
    // first in list order (chrome before vitest), unknown newest first among
    // equals, then later: cargo before postgres, the database last.
    assert_eq!(f.memory_order(), [7, 6, 5, 4, 3, 2]);
}

#[test]
fn a_smaller_fast_growing_test_runner_beats_a_stable_large_database() {
    let mut f = Fixture::new();
    f.add(2, Some(1), "postgres", "postgres -D /data", 2 * GB);
    f.add(3, Some(1), "node", "node jest", 300 * MB);
    f.sample(0);
    f.get(3).memory = 1500 * MB;
    f.sample(30_000);
    assert_eq!(f.memory_order()[0], 3);
    // A database that grows fast is the victim, even from `later`.
    let mut f = Fixture::new();
    f.add(2, Some(1), "postgres", "postgres -D /data", 2 * GB);
    f.add(3, Some(1), "node", "node jest", 300 * MB);
    f.sample(0);
    f.get(2).memory = 9 * GB;
    f.sample(60_000);
    assert_eq!(f.memory_order()[0], 2);
}

#[test]
fn growth_counts_the_whole_subtree_and_the_kill_takes_it() {
    let mut f = Fixture::new();
    f.add(2, Some(1), "npm", "npm test", 50 * MB);
    f.add(3, Some(2), "node", "node worker.js", 100 * MB);
    f.sample(0);
    f.get(3).memory = 3 * GB;
    f.sample(30_000);
    let skip = HashSet::new();
    let choice = Choice {
        policy: &f.policy,
        history: &f.history,
        machine: Machine::Host,
        machine_total: 16 * GB,
        skip: &skip,
    };
    let victims = choice.for_memory(&f.processes);
    assert_eq!(victims[0].display_id, "2");
    assert_eq!(victims[0].members.len(), 2);
    assert_eq!(victims[0].memory, 50 * MB + 3 * GB);
}

#[test]
fn unknown_never_protects_unlisted_processes() {
    let mut f = Fixture::new();
    f.policy.unknown = UnknownProcesses::Never;
    f.add(2, Some(1), "python", "python app.py", GB);
    f.add(3, Some(1), "cargo", "cargo test", GB);
    f.sample(0);
    assert_eq!(f.memory_order(), [3]);
}

#[test]
fn disk_picks_the_fastest_writer_only() {
    let mut f = Fixture::new();
    f.add(2, Some(1), "node", "node a.js", GB);
    f.add(3, Some(1), "dd", "dd of=/x", MB);
    f.add(4, Some(1), "cp", "cp a b", MB);
    for (pid, written) in [(2, 0), (3, 0), (4, 0)] {
        f.get(pid).written = Some(written);
    }
    f.sample(0);
    f.get(3).written = Some(10 * GB);
    f.get(4).written = Some(GB);
    f.sample(10_000);
    let skip = HashSet::new();
    let choice = Choice {
        policy: &f.policy,
        history: &f.history,
        machine: Machine::Host,
        machine_total: 16 * GB,
        skip: &skip,
    };
    let order: Vec<_> = choice
        .for_disk(&f.processes)
        .iter()
        .map(|v| v.display_id.clone())
        .collect();
    assert_eq!(order, ["3", "4"]);
}

#[test]
fn guest_trees_and_containers_rank_with_the_same_rules() {
    let mut f = Fixture::new();
    let target = GuestTarget {
        distro: "Debian".into(),
        account: Some("me".into()),
    };
    let guest = |pid: u32, parent: Option<u32>, name: &str, memory: u64, tab: TabId| Process {
        key: VictimKey::Guest {
            target: target.clone(),
            pid,
            ticks: 1,
            marker: tab.to_string(),
        },
        tab: Some(tab),
        machine: Machine::Host,
        pid,
        parent,
        name: name.into(),
        command_line: name.into(),
        memory,
        written: None,
        started_ms: 1,
        root: parent.is_none(),
        protected: false,
    };
    let tab = f.tab;
    f.processes.push(guest(100, None, "bash", MB, tab));
    f.processes.push(guest(101, Some(100), "pytest", GB, tab));
    f.processes.push(Process {
        key: VictimKey::Container {
            id: "ab".repeat(32),
        },
        tab: None,
        machine: Machine::Host,
        pid: 0,
        parent: None,
        name: "db".into(),
        command_line: "postgres:16 postgres".into(),
        memory: 4 * GB,
        written: None,
        started_ms: 0,
        root: false,
        protected: false,
    });
    f.sample(0);
    // pytest (first), then the postgres container (later); the guest shell stays.
    assert_eq!(f.memory_order(), [101, 0]);
}

#[test]
fn a_console_host_child_neither_shields_its_process_nor_is_picked() {
    let mut f = Fixture::new();
    f.add(2, Some(1), "node.exe", "node hog.js", 100 * MB);
    f.add(3, Some(2), "conhost.exe", "conhost.exe 0xffffffff", 10 * MB);
    f.sample(0);
    f.get(2).memory = 4 * GB;
    f.sample(4_000);
    assert_eq!(f.memory_order(), [2]);
}
