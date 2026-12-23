//! How started terminals go away: a failed start, a finished program, a
//! detached close, and making room for a new one.
use super::{service::not_found, DetachedClose};
use crate::{
    close::{CloseDone, CloseTarget, STOP_DEADLINE},
    Service,
};
use anyhow::Result;
use shellfox_core::TabId;
use shellfox_runtime::Phase;
use std::time::Instant;

impl Service {
    /// Closes and forgets a terminal that failed to start, with its tab: the
    /// caller gets the error, so nobody would come back to close it.
    pub(super) fn drop_failed_start(&mut self, tab: TabId) {
        let Some(identity) = self.registration(tab) else {
            if let Err(error) = self.host.close_tab(tab) {
                eprintln!("The tab of a failed start could not be removed: {error:#}");
            }
            return;
        };
        self.spawned.start_failed(tab);
        if self.spawned.is_detached(tab) {
            let _ = self.begin_terminal_stop(identity);
        } else if !self.metadata_busy() {
            self.close_exited(tab, CloseTarget::Tab(tab));
        }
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
    /// Answers detached closes whose runtime stopped, and forgets terminals
    /// whose start failed once they closed.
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
            if !self.spawned.is_detached(tab) {
                if !self.metadata_busy() && self.assert_accepting().is_ok() {
                    self.close_exited(tab, CloseTarget::Tab(tab));
                }
                continue;
            }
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
