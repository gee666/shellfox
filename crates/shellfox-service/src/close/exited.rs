//! A shell or program that exits on its own takes its tab with it, as 0.9's
//! `reconcileExits` deleted the record (docs/database-retention.md), and its
//! subtabs too, as closing the tab does. A program's result stays readable by
//! ID for a while. A tab whose start failed keeps its error, and automation
//! tabs keep their result. A host stop or a close isn't an exit.
use super::CloseTarget;
use crate::Service;
use anyhow::Result;
use shellfox_core::{TabId, TerminalIdentity};
use shellfox_runtime::{Phase, SourceKind};
use std::time::{Duration, Instant};

/// Pause before a failed removal is tried again. Metadata writes wait during a
/// close, so a subtab that won't stop must not keep one in flight all the time.
const RETRY: Duration = Duration::from_secs(15);

impl Service {
    /// Removes exited tabs and their subtabs through the close route, which
    /// confirms every runtime is gone before it deletes a row. Runs on every
    /// owner pass.
    pub(crate) fn remove_exited_tabs(&mut self) {
        if self.assert_accepting().is_err() {
            return;
        }
        self.exit_attempts
            .retain(|tab, _| self.terminals.contains_key(tab));
        let exited: Vec<_> = self
            .terminals
            .iter()
            .filter(|(tab, terminal)| {
                terminal.runtime.source_kind() == SourceKind::OwnedPty
                    && terminal.runtime.phase() == Phase::Closed
                    && matches!(terminal.startup, Some(Ok(())))
                    // It has no tab to remove.
                    && !self.spawned.is_detached(**tab)
                    // Its create or activate reply reports the start first.
                    && !self.launch_replies.iter().any(|(waiting, ..)| waiting == *tab)
            })
            .map(|(tab, terminal)| TerminalIdentity {
                tab_id: *tab,
                generation: terminal.runtime.identity().generation,
            })
            .collect();
        for identity in exited {
            if self.metadata_busy() {
                return;
            }
            // An exited parent earlier in this pass may have taken it along.
            if !self.terminals.contains_key(&identity.tab_id) {
                continue;
            }
            if self.spawned.program(identity.tab_id).is_none() {
                self.close_exited(identity.tab_id, CloseTarget::Terminal(identity));
            } else if let Err(error) = self.remove_exited_program(identity.tab_id) {
                eprintln!("A finished program's tab could not be removed: {error:#}");
            }
        }
    }
    /// Closes the subtabs first: the program's own terminal outlives its tab,
    /// so it can't be part of their close.
    fn remove_exited_program(&mut self, tab: TabId) -> Result<()> {
        while let Some(subtab) = self.first_subtab(tab)? {
            if !self.close_exited(subtab, CloseTarget::Tab(subtab)) || self.metadata_busy() {
                return Ok(());
            }
        }
        if self.exit_attempt(tab) {
            self.release_finished_program(tab)?;
        }
        Ok(())
    }
    fn first_subtab(&self, tab: TabId) -> Result<Option<TabId>> {
        let snapshot = self.host.snapshot()?;
        Ok(snapshot
            .sessions
            .iter()
            .find(|session| session.tabs.iter().any(|row| row.id == tab))
            .and_then(|session| session.tab_tree().children(Some(tab)).first().copied()))
    }
    /// Starts a close unless one for `tab` failed just now. False if it didn't.
    pub(crate) fn close_exited(&mut self, tab: TabId, target: CloseTarget) -> bool {
        if !self.exit_attempt(tab) {
            return false;
        }
        self.begin_close(
            target,
            Box::new(move |result| {
                if let Err(error) = result {
                    eprintln!("Tab {tab} could not be removed after an exit: {error:#}");
                }
            }),
        );
        true
    }
    /// Records an attempt to remove `tab`; false within `RETRY` of the last one.
    fn exit_attempt(&mut self, tab: TabId) -> bool {
        let now = Instant::now();
        let recent = |at: &Instant| now.duration_since(*at) < RETRY;
        if self.exit_attempts.get(&tab).is_some_and(recent) {
            return false;
        }
        self.exit_attempts.insert(tab, now);
        true
    }
}
