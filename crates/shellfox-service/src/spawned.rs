//! Terminals that integrations start: a program in place of the shell, extra
//! variables, and terminals that run without a session until one adopts them.
//! A detached terminal has no saved tab, so it never outlives its host.
use serde::{Deserialize, Serialize};
use shellfox_core::{EnvVar, Generation, ProfileId, SessionId, TabId};
use shellfox_protocol::{validation::ensure, ScreenState, Validate, ValidationError};
use std::collections::{BTreeMap, HashSet};

mod service;

/// `shellfox terminals start|run`: one new terminal.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpawnTerminal {
    /// None starts it without a session.
    #[serde(default)]
    pub session_id: Option<SessionId>,
    /// Makes it a subtab of this tab of `session_id`.
    #[serde(default)]
    pub parent_tab_id: Option<TabId>,
    #[serde(default)]
    pub title: Option<String>,
    /// An existing absolute directory.
    pub cwd: String,
    /// The shell, and the profile its saved tab keeps. None picks the
    /// folder's profile, as a new tab does.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// Runs this program in place of the shell.
    #[serde(default)]
    pub command: Option<TerminalCommand>,
    /// Over the Settings and session variables.
    #[serde(default)]
    pub env: Vec<EnvVar>,
}
/// A program and its literal arguments. A bare name is found on PATH.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalCommand {
    pub program: String,
    pub args: Vec<String>,
}
// Debug must never show arguments or variable values; logs may record it.
impl std::fmt::Debug for SpawnTerminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpawnTerminal(<redacted>)")
    }
}
impl Validate for SpawnTerminal {
    fn validate(&self) -> Result<(), ValidationError> {
        let core = |result: shellfox_core::Result<()>| result.map_err(|_| ValidationError);
        core(shellfox_core::validation::cwd(&self.cwd))?;
        if let Some(title) = &self.title {
            core(shellfox_core::validation::title(title))?;
        }
        core(shellfox_core::validate_env(&self.env, cfg!(windows)))?;
        ensure(self.parent_tab_id.is_none() || self.session_id.is_some())?;
        if let Some(command) = &self.command {
            // A profile picks a shell; a program runs in place of it.
            ensure(self.profile_id.is_none())?;
            ensure(!command.program.is_empty() && command.args.len() <= 4096)?;
            for text in std::iter::once(&command.program).chain(&command.args) {
                ensure(text.encode_utf16().count() <= 32768 && !text.contains('\0'))?;
            }
        }
        Ok(())
    }
}

/// One terminal's state for `terminals start|open|detach|list --detached`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalRecord {
    pub tab_id: TabId,
    /// Null while it runs without a session.
    pub session_id: Option<SessionId>,
    pub generation: Generation,
    pub title: String,
    pub cwd: String,
    /// The program it runs; null for a shell.
    pub program: Option<String>,
    pub state: ScreenState,
    /// Set once the program or shell exited.
    pub exit_code: Option<i64>,
}
impl Validate for TerminalRecord {
    fn validate(&self) -> Result<(), ValidationError> {
        ensure(self.title.len() <= 1024 && self.cwd.len() <= 32768)?;
        if let Some(code) = self.exit_code {
            shellfox_protocol::validation::integer(code)?;
        }
        ensure(self.program.as_ref().is_none_or(|p| p.len() <= 32768))
    }
}

/// Finished programs whose tab is gone but whose output and exit code can still
/// be read by ID, for a `wait` or `run` that looks after the exit.
const KEPT_RESULTS: usize = 16;

/// What the owner remembers about the terminals this module started.
#[derive(Default)]
pub(crate) struct Spawned {
    /// Terminals without a saved tab, by tab ID.
    detached: BTreeMap<TabId, Detached>,
    /// Starts, for evicting the oldest finished detached terminal first.
    next_order: u64,
    /// The program each command terminal runs.
    programs: BTreeMap<TabId, String>,
    /// Detached terminals whose start failed; removed once closed.
    failed: HashSet<TabId>,
    /// Closes of detached terminals waiting for their runtime to stop.
    pub(crate) closing: Vec<DetachedClose>,
}
pub(crate) struct DetachedClose {
    pub identity: shellfox_core::TerminalIdentity,
    pub deadline: std::time::Instant,
    pub done: crate::close::CloseDone,
}
/// The saved-tab fields a detached terminal gets when a session adopts it.
#[derive(Clone)]
pub(crate) struct Detached {
    pub title: Option<String>,
    pub cwd: String,
    pub profile_id: ProfileId,
    order: u64,
    /// A session's program that finished: only its result is left, unlisted.
    result: bool,
}
impl Spawned {
    pub(crate) fn is_detached(&self, tab: TabId) -> bool {
        self.detached.contains_key(&tab)
    }
    /// A finished program or detached terminal stays readable by ID. A shell
    /// tab goes with its shell, exit code and all.
    pub(crate) fn keeps_result(&self, tab: TabId) -> bool {
        self.programs.contains_key(&tab) || self.detached.contains_key(&tab)
    }
    pub(crate) fn program(&self, tab: TabId) -> Option<&str> {
        self.programs.get(&tab).map(String::as_str)
    }
    pub(crate) fn detached(&self, tab: TabId) -> Option<&Detached> {
        self.detached.get(&tab)
    }
    /// Detached tabs, oldest start first.
    pub(crate) fn by_age(&self) -> Vec<TabId> {
        let mut tabs: Vec<_> = self.detached.iter().collect();
        tabs.sort_by_key(|(_, detached)| detached.order);
        tabs.into_iter().map(|(tab, _)| *tab).collect()
    }
    /// `by_age` without the results of finished session programs.
    pub(crate) fn listed(&self) -> Vec<TabId> {
        let mut tabs = self.by_age();
        tabs.retain(|tab| !self.detached[tab].result);
        tabs
    }
    /// Marks a detached terminal as a session program's result. Returns the
    /// oldest result once there are more than `KEPT_RESULTS`.
    pub(crate) fn keep_result(&mut self, tab: TabId) -> Option<TabId> {
        self.detached.get_mut(&tab)?.result = true;
        let mut results = self.by_age();
        results.retain(|tab| self.detached[tab].result);
        (results.len() > KEPT_RESULTS).then(|| results[0])
    }
    pub(crate) fn started(&mut self, tab: TabId, program: Option<String>) {
        if let Some(program) = program {
            self.programs.insert(tab, program);
        }
    }
    pub(crate) fn detach(
        &mut self,
        tab: TabId,
        title: Option<String>,
        cwd: String,
        profile_id: ProfileId,
    ) {
        self.next_order += 1;
        let order = self.next_order;
        self.detached.insert(
            tab,
            Detached {
                title,
                cwd,
                profile_id,
                order,
                result: false,
            },
        );
    }
    pub(crate) fn adopted(&mut self, tab: TabId) -> Option<Detached> {
        self.failed.remove(&tab);
        self.detached.remove(&tab)
    }
    pub(crate) fn start_failed(&mut self, tab: TabId) {
        if self.detached.contains_key(&tab) {
            self.failed.insert(tab);
        }
    }
    pub(crate) fn failed(&self) -> Vec<TabId> {
        self.failed.iter().copied().collect()
    }
    /// Stops retrying the cleanup of a failed start; the error was reported.
    pub(crate) fn give_up(&mut self, tab: TabId) {
        self.failed.remove(&tab);
    }
    /// When the earliest detached close gives up.
    pub(crate) fn deadline(&self) -> Option<std::time::Instant> {
        self.closing.iter().map(|close| close.deadline).min()
    }
    /// The terminal is gone.
    pub(crate) fn forget(&mut self, tab: TabId) {
        self.detached.remove(&tab);
        self.programs.remove(&tab);
        self.failed.remove(&tab);
    }
}

/// `extra` over `base`, matching names the way the platform does.
pub(crate) fn overlay(mut base: Vec<EnvVar>, extra: Vec<EnvVar>) -> Vec<EnvVar> {
    for entry in extra {
        base.retain(|old| {
            if cfg!(windows) {
                !old.name.eq_ignore_ascii_case(&entry.name)
            } else {
                old.name != entry.name
            }
        });
        base.push(entry);
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(name: &str, value: &str) -> EnvVar {
        EnvVar {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn extra_variables_replace_saved_ones_by_platform_name_rules() {
        let merged = overlay(
            vec![var("PATH", "/saved"), var("KEEP", "1")],
            vec![var("Path", "/extra"), var("NEW", "2")],
        );
        let names: Vec<_> = merged.iter().map(|v| v.name.as_str()).collect();
        if cfg!(windows) {
            assert_eq!(names, ["KEEP", "Path", "NEW"]);
        } else {
            assert_eq!(names, ["PATH", "KEEP", "Path", "NEW"]);
        }
    }

    #[test]
    fn detached_and_program_terminals_keep_their_result() {
        let mut spawned = Spawned::default();
        let (shell, program, attached) = (TabId::new(), TabId::new(), TabId::new());
        let profile = ProfileId::new("cmd").unwrap();
        spawned.detach(shell, None, "/".into(), profile.clone());
        spawned.detach(program, None, "/".into(), profile);
        spawned.started(program, Some("node".into()));
        assert!(spawned.keeps_result(shell) && spawned.keeps_result(program));
        assert!(!spawned.keeps_result(attached));
        assert_eq!(spawned.by_age(), [shell, program]);
        // An adopted shell is an ordinary tab; a program's result outlives its tab.
        spawned.adopted(shell);
        spawned.adopted(program);
        assert!(!spawned.keeps_result(shell) && spawned.keeps_result(program));
        spawned.forget(program);
        assert!(!spawned.keeps_result(program));
    }

    #[test]
    fn only_the_newest_results_of_session_programs_are_kept_and_none_is_listed() {
        let mut spawned = Spawned::default();
        let profile = ProfileId::new("cmd").unwrap();
        let running = TabId::new();
        spawned.detach(running, None, "/".into(), profile.clone());
        let results: Vec<_> = (0..=KEPT_RESULTS).map(|_| TabId::new()).collect();
        for (index, tab) in results.iter().enumerate() {
            spawned.detach(*tab, None, "/".into(), profile.clone());
            let surplus = (index == KEPT_RESULTS).then_some(results[0]);
            assert_eq!(spawned.keep_result(*tab), surplus);
        }
        assert_eq!(spawned.listed(), [running]);
    }

    #[test]
    fn a_spawn_request_rejects_bad_programs_and_variables() {
        let spawn = |command: Option<TerminalCommand>, env: Vec<EnvVar>| SpawnTerminal {
            session_id: None,
            parent_tab_id: None,
            title: None,
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            profile_id: None,
            command,
            env,
        };
        let program = |program: &str| {
            Some(TerminalCommand {
                program: program.into(),
                args: vec!["".into(), "a b".into()],
            })
        };
        assert!(spawn(program("node"), vec![var("A", "1")])
            .validate()
            .is_ok());
        assert!(spawn(program(""), vec![]).validate().is_err());
        assert!(spawn(program("a\0b"), vec![]).validate().is_err());
        assert!(spawn(None, vec![var("A=B", "1")]).validate().is_err());
        assert!(spawn(None, vec![var("A", "1"), var("A", "2")])
            .validate()
            .is_err());
        let orphan = SpawnTerminal {
            parent_tab_id: Some(TabId::new()),
            ..spawn(None, vec![])
        };
        assert!(orphan.validate().is_err());
    }
}
