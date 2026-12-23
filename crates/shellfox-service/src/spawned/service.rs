use super::*;
use crate::close::{CloseDone, STOP_DEADLINE};
use crate::{
    launch::LaunchPlan,
    local_api::LocalApiResponse,
    owner::launching::{LaunchAnswer, LaunchFailure},
    Service,
};
use anyhow::{Context, Result};
use shellfox_core::{AddTab, TerminalIdentity, TerminalLaunch, WslLaunchBinding};
use shellfox_protocol::{AppError, ErrorCode};
use shellfox_runtime::{Phase, SourceKind};
use shellfox_terminal::PtyCommand;
use std::time::Instant;

fn refused(code: ErrorCode, message: &str) -> anyhow::Error {
    anyhow::Error::new(AppError {
        code,
        message: message.into(),
        retryable: false,
    })
}
/// LAUNCH_FAILED, naming what failed to start. A tab added for it stays, as
/// for a new tab whose shell fails, so the message names it for closing.
fn failure(error: &anyhow::Error, tab: Option<TabId>) -> anyhow::Error {
    let cause = error.root_cause();
    let kept = tab.map_or(String::new(), |tab| {
        format!(" Its tab {tab} stays in the session.")
    });
    anyhow::Error::new(LaunchFailure(format!(
        "The terminal could not be started: {cause}{kept}"
    )))
}
fn not_found() -> anyhow::Error {
    refused(ErrorCode::NotFound, "Terminal not found.")
}

impl Service {
    /// Starts one terminal, in a new tab of its session or detached. The reply
    /// waits for the start, as a new tab's does.
    pub(crate) fn spawn_terminal(&mut self, input: SpawnTerminal) -> Result<LocalApiResponse> {
        self.assert_accepting()?;
        let profile_id = match input.profile_id {
            Some(profile) => profile,
            None => {
                let saved = self.host().preferences()?.default_profile_id;
                self.folder_launch_profile(&saved, &input.cwd)
                    .map_err(|error| failure(&error, None))?
            }
        };
        let program = input.command.as_ref().map(|c| c.program.clone());
        let command = input.command.map(|command| PtyCommand {
            program: command.program.into(),
            args: command.args.into_iter().map(Into::into).collect(),
        });
        let detached = input.session_id.is_none();
        let mut launch = match input.session_id {
            Some(session) => {
                let added = AddTab {
                    title: input.title.clone(),
                    cwd: Some(input.cwd.clone()),
                    profile_id: profile_id.clone(),
                    parent_id: input.parent_tab_id,
                };
                let snapshot = self.host().add_tab(session, added)?;
                let tab = snapshot
                    .selection
                    .tab_id
                    .context("The new tab is missing.")?;
                self.host().terminal_launch(tab)?
            }
            None => TerminalLaunch {
                // Never saved: membership comes from the tab a session adopts.
                session_id: SessionId::new(),
                tab_id: TabId::new(),
                wsl_launch: WslLaunchBinding::for_new_tab(&profile_id),
                profile_id: profile_id.clone(),
                cwd: input.cwd.clone(),
                env: self.host().terminal_env()?,
            },
        };
        let tab = launch.tab_id;
        launch.env = overlay(launch.env, input.env);
        let plan = LaunchPlan {
            command,
            detached,
            ..LaunchPlan::default()
        };
        let kept = (!detached).then_some(tab);
        self.start_launch(launch, plan)
            .map_err(|error| failure(&error, kept))?;
        if detached {
            self.spawned.detach(tab, input.title, input.cwd, profile_id);
            let identity = self.terminals[&tab].runtime.identity();
            self.activity.owner.set_home(identity, None);
        }
        self.spawned.started(tab, program);
        if self.begin_start(tab)? {
            self.launch_begun = Some((tab, LaunchAnswer::Terminal));
            return Ok(LocalApiResponse::Done {});
        }
        self.spawned_reply(tab)
    }
    /// The reply to a spawn whose start settled. A detached terminal that
    /// failed to start is closed and forgotten.
    pub(crate) fn spawned_reply(&mut self, tab: TabId) -> Result<LocalApiResponse> {
        match self.start_terminal(tab) {
            Ok(()) => Ok(LocalApiResponse::Terminal(self.terminal_record(tab)?)),
            Err(error) => {
                if self.spawned.is_detached(tab) {
                    self.spawned.start_failed(tab);
                    if let Some(identity) = self.registration(tab) {
                        let _ = self.begin_terminal_stop(identity);
                    }
                }
                let kept = (!self.spawned.is_detached(tab)).then_some(tab);
                Err(failure(&error, kept))
            }
        }
    }
    fn registration(&self, tab: TabId) -> Option<TerminalIdentity> {
        let terminal = self.terminals.get(&tab)?;
        Some(TerminalIdentity {
            tab_id: tab,
            generation: terminal.runtime.identity().generation,
        })
    }
    pub(crate) fn terminal_record(&self, tab: TabId) -> Result<TerminalRecord> {
        let terminal = self.terminals.get(&tab).ok_or_else(not_found)?;
        let closed = terminal.runtime.phase() == Phase::Closed;
        let program = self.spawned.program(tab).map(str::to_owned);
        let (session_id, title, cwd) = match self.spawned.detached(tab) {
            Some(detached) => {
                let title = detached.title.clone();
                let named = program.as_deref().unwrap_or("Shell");
                (
                    None,
                    title.unwrap_or_else(|| named.into()),
                    detached.cwd.clone(),
                )
            }
            None => {
                let snapshot = self.host().snapshot()?;
                let row = snapshot
                    .sessions
                    .iter()
                    .flat_map(|session| &session.tabs)
                    .find(|row| row.id == tab)
                    .ok_or_else(not_found)?;
                (Some(row.session_id), row.title.clone(), row.cwd.clone())
            }
        };
        Ok(TerminalRecord {
            tab_id: tab,
            session_id,
            generation: terminal.runtime.identity().generation,
            title,
            cwd,
            program,
            state: if closed {
                ScreenState::Closed
            } else {
                ScreenState::Open
            },
            exit_code: closed.then(|| terminal.runtime.exit_code()).flatten(),
        })
    }
    pub(crate) fn detached_terminals(&self) -> Result<Vec<TerminalRecord>> {
        self.spawned
            .listed()
            .into_iter()
            .filter(|tab| self.terminals.contains_key(tab))
            .map(|tab| self.terminal_record(tab))
            .collect()
    }
    /// Gives a running terminal to `session` as its last tab, a subtab of
    /// `parent` if set, or takes it out of its session (None) while it keeps
    /// running.
    pub(crate) fn move_terminal(
        &mut self,
        tab: TabId,
        session: Option<SessionId>,
        parent: Option<TabId>,
    ) -> Result<TerminalRecord> {
        self.assert_accepting()?;
        if parent.is_some() && session.is_none() {
            return Err(refused(ErrorCode::Validation, "A subtab needs a session."));
        }
        let terminal = self.terminals.get(&tab).ok_or_else(not_found)?;
        if terminal.runtime.source_kind() != SourceKind::OwnedPty {
            return Err(refused(
                ErrorCode::Unsupported,
                "Automation views stay in their own session.",
            ));
        }
        if terminal.start_deadline.is_some() {
            return Err(refused(
                ErrorCode::Validation,
                "The terminal is still starting.",
            ));
        }
        let identity = terminal.runtime.identity();
        let closed = terminal.runtime.phase() == Phase::Closed;
        match session {
            Some(session) => {
                let Some(detached) = self.spawned.detached(tab).cloned() else {
                    return Err(refused(
                        ErrorCode::Validation,
                        "The terminal already belongs to a session. Detach it first.",
                    ));
                };
                // A tab goes when its shell or program exits, so it would vanish at once.
                if closed {
                    return Err(refused(
                        ErrorCode::Validation,
                        "The terminal already exited. Read or close it by its ID instead.",
                    ));
                }
                let adopted = shellfox_host::AdoptedTab {
                    id: tab,
                    title: detached.title,
                    cwd: detached.cwd,
                    profile_id: detached.profile_id,
                    parent_id: parent,
                };
                self.host()
                    .adopt_terminal(session, identity.generation, adopted)?;
                self.spawned.adopted(tab);
            }
            None => {
                if self.spawned.is_detached(tab) {
                    return Err(refused(
                        ErrorCode::Validation,
                        "The terminal is already detached.",
                    ));
                }
                let snapshot = self.host().snapshot()?;
                let row = snapshot
                    .sessions
                    .iter()
                    .flat_map(|session| &session.tabs)
                    .find(|row| row.id == tab)
                    .ok_or_else(not_found)?;
                if row.profile_id.as_str() == crate::ADMIN_POWERSHELL_PROFILE {
                    return Err(refused(
                        ErrorCode::Unsupported,
                        "Administrator terminals stay in their session.",
                    ));
                }
                let title = (!row.use_process_title).then(|| row.title.clone());
                let (cwd, profile_id) = (row.cwd.clone(), row.profile_id.clone());
                // No client may keep control of a terminal it no longer shows:
                // take it from the view that has it, then let go.
                if self.controlled(tab) {
                    let controller = self.allocate_viewer_id()?;
                    self.attach(tab, controller, true)?;
                    self.detach_controller(controller);
                }
                self.host().release_terminal(TerminalIdentity {
                    tab_id: tab,
                    generation: identity.generation,
                })?;
                self.spawned.detach(tab, title, cwd, profile_id);
            }
        }
        self.activity.owner.set_home(identity, session);
        self.activity.dirty = true;
        self.terminal_record(tab)
    }
    /// Removes the tab of a program that exited, as `detach` does. Its result
    /// stays readable by ID. The caller has closed its subtabs.
    pub(crate) fn release_finished_program(&mut self, tab: TabId) -> Result<()> {
        if let Some(terminal) = self.terminals.get_mut(&tab) {
            // Still set when everyone waiting for the start left early.
            terminal.start_deadline = None;
        }
        self.move_terminal(tab, None, None)?;
        let surplus = self.spawned.keep_result(tab);
        if let Some(identity) = surplus.and_then(|tab| self.registration(tab)) {
            self.confirm_stopped(identity)?;
        }
        Ok(())
    }
    /// Stops a detached terminal and forgets it. `done` answers once it
    /// stopped, on a later owner pass, so other clients aren't held up.
    pub(crate) fn close_detached(&mut self, tab: TabId, done: CloseDone) {
        let Some(identity) = self.registration(tab) else {
            return done(Err(not_found()));
        };
        if let Err(error) = self.begin_terminal_stop(identity) {
            return done(Err(error));
        }
        self.spawned.closing.push(DetachedClose {
            identity,
            deadline: Instant::now() + STOP_DEADLINE,
            done,
        });
        self.pump_spawned();
    }
    /// Answers detached closes whose runtime stopped, and forgets detached
    /// terminals whose start failed once they closed.
    pub(crate) fn pump_spawned(&mut self) {
        for close in std::mem::take(&mut self.spawned.closing) {
            let result = match self.confirm_stopped(close.identity) {
                Ok(false) if Instant::now() < close.deadline => {
                    self.spawned.closing.push(close);
                    continue;
                }
                Ok(false) => Err(anyhow::anyhow!(
                    "Owned terminal cleanup not confirmed; the terminal is retained."
                )),
                Ok(true) => self.host().snapshot().map_err(Into::into),
                Err(error) => Err(error),
            };
            (close.done)(result);
        }
        for tab in self.spawned.failed() {
            let Some(identity) = self.registration(tab) else {
                self.spawned.forget(tab);
                continue;
            };
            if let Err(error) = self.confirm_stopped(identity) {
                eprintln!(
                    "A detached terminal that failed to start could not be cleaned up: {error:#}"
                );
                self.spawned.give_up(tab);
            }
        }
    }
    /// Makes room for a new terminal: the oldest finished detached ones go.
    pub(crate) fn evict_finished_detached(&mut self, most: usize) {
        for tab in self.spawned.by_age() {
            if self.terminals.len() < most {
                return;
            }
            let finished = self
                .terminals
                .get(&tab)
                .is_some_and(|terminal| terminal.runtime.phase() == Phase::Closed);
            if let Some(identity) = self.registration(tab).filter(|_| finished) {
                let _ = self.confirm_stopped(identity);
            }
        }
    }
}
