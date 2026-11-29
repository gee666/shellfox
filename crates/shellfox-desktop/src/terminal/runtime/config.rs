//! Terminal settings (parser colors, size) sent to the runtime.
//!
//! A settings change is state, not input: it is never an error when the
//! runtime cannot take it now. It stays due and goes out once there is room,
//! and only the latest value is ever sent.
use super::{Backend, Pending, TerminalView};
use anyhow::Result;
use shellfox_ghostty_vt::TerminalColors;
use shellfox_runtime::Command;

/// The parser colors the terminal last accepted, so unchanged colors are not resent.
#[derive(Default)]
pub(in crate::terminal) struct ColorSync {
    accepted: Option<TerminalColors>,
}
impl ColorSync {
    /// Offers `desired` unless the terminal already has it. A refused offer
    /// stays due, and the next call offers whatever is desired by then.
    pub fn sync(
        &mut self,
        desired: TerminalColors,
        offer: impl FnOnce(&TerminalColors) -> Result<bool>,
    ) -> Result<()> {
        if self.accepted.as_ref() != Some(&desired) && offer(&desired)? {
            self.accepted = Some(desired);
        }
        Ok(())
    }
}

impl TerminalView {
    /// Queues a settings command. False means the runtime cannot take it now
    /// (busy, controlled elsewhere, stopped); the caller keeps it due.
    pub(in crate::terminal) fn submit_setting(&mut self, command: Command) -> bool {
        if !matches!(self.backend, Backend::Attached(_))
            || self.detached
            || self.control_blocked
            || self
                .outbox
                .enqueue_with_input(command, Pending::Applied, None)
                .is_err()
        {
            return false;
        }
        self.flush_outbox()
    }

    /// Sends the theme's parser colors if the terminal does not have them yet.
    pub(in crate::terminal) fn sync_colors(&mut self) -> Result<()> {
        // Observer themes are local. Only a controller changes parser colors.
        if self.failed
            || self.closing
            || matches!(self.backend, Backend::Attached(_)) && self.lease.is_none()
        {
            return Ok(());
        }
        let mut sync = std::mem::take(&mut self.colors);
        let result = sync.sync(self.theme.colors(), |colors| {
            self.apply_terminal(
                |lease| Command::Colors {
                    lease,
                    colors: Box::new(colors.clone()),
                },
                |terminal| terminal.set_colors(colors),
            )
        });
        self.colors = sync;
        result
    }

    pub(super) fn sync_colors_or_reject(&mut self) {
        if let Err(error) = self.sync_colors() {
            self.reject(error);
        }
    }

    /// Sends what a fresh attachment needs: the current colors and size.
    pub(in crate::terminal) fn sync_configuration(&mut self) {
        if self.failed || self.closing {
            return;
        }
        self.sync_colors_or_reject();
        if let Some(lease) = self.lease {
            let (cols, rows) = self.grid;
            self.submit_setting(Command::Resize { lease, cols, rows });
        }
    }
}
