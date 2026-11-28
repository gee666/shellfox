//! The host's terminal upload inbox (`<data>/uploads`) and its cleanup. A finished upload is
//! deleted after the `uploadDeleteHours` setting, or once its terminal tab is gone, unless
//! the setting keeps uploads. Leftovers from an earlier run are swept when the host starts.
//! Nothing here can stop the host: a failure is logged and retried at the next use.
use crate::Service;
use shellfox_remote::terminal_upload::{UploadInbox, UploadLimits};
use std::{
    collections::HashSet,
    time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;
#[cfg(test)]
mod tests;

/// The longest the owner waits between sweeps, so a changed system clock is caught up.
const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub(crate) struct TerminalUploads {
    /// Out while a remote request uses it.
    inbox: Option<UploadInbox>,
    /// The host revision the last sweep saw: a closed tab or a new setting changes it.
    revision: Option<u64>,
    next_sweep: Option<Instant>,
}

impl Service {
    fn upload_root(&self) -> std::path::PathBuf {
        self.directory.join(crate::security::UPLOADS_DIRECTORY)
    }
    /// Sweeps an inbox an earlier run left. A host that never received an upload has none.
    pub(crate) fn open_existing_uploads(&mut self) {
        if std::fs::symlink_metadata(self.upload_root()).is_ok() {
            if let Err(error) = self.open_uploads() {
                eprintln!(
                    "Terminal uploads were not cleaned up; retrying at the next upload: {error}"
                );
            }
        }
    }
    fn open_uploads(&mut self) -> shellfox_remote::terminal_upload::Result<()> {
        let retention = self
            .host
            .global_settings()
            .map(|settings| settings.upload_retention())
            .unwrap_or(UploadLimits::default().saved_ttl);
        let inbox = UploadInbox::open(
            self.upload_root(),
            UploadLimits {
                saved_ttl: retention,
                ..UploadLimits::default()
            },
        )?;
        self.uploads.inbox = Some(inbox);
        self.uploads.revision = None;
        self.sweep_uploads();
        Ok(())
    }
    /// The inbox for one upload step, opened at the first one; `None` if it can't be.
    /// Return it with `put_uploads`.
    pub(crate) fn take_uploads(&mut self) -> Option<UploadInbox> {
        if self.uploads.inbox.is_none() {
            if let Err(error) = self.open_uploads() {
                eprintln!("Terminal upload inbox unavailable: {error}");
            }
        }
        // A setting changed since the last sweep applies before this upload.
        self.pump_uploads();
        self.uploads.inbox.take()
    }
    pub(crate) fn put_uploads(&mut self, inbox: UploadInbox) {
        self.uploads.inbox = Some(inbox);
    }
    /// Ends a disconnected view's unfinished uploads.
    pub(crate) fn cancel_uploads(&mut self, owner: &str) {
        if let Some(inbox) = &mut self.uploads.inbox {
            let _ = inbox.cancel_actor(owner);
        }
    }
    /// When the owner must sweep next. None without an inbox, or while a close or shutdown
    /// holds metadata.
    pub(crate) fn upload_deadline(&self) -> Option<Instant> {
        self.uploads.inbox.as_ref()?;
        if self.stopping || self.metadata_closing {
            return None;
        }
        if self.uploads.revision != Some(self.host.revision()) {
            return Some(Instant::now());
        }
        self.uploads.next_sweep
    }
    pub(crate) fn pump_uploads(&mut self) {
        if self
            .upload_deadline()
            .is_some_and(|at| at <= Instant::now())
        {
            self.sweep_uploads();
        }
    }
    fn sweep_uploads(&mut self) {
        let revision = self.host.revision();
        let (Ok(snapshot), Ok(settings)) = (self.host.snapshot(), self.host.global_settings())
        else {
            return self.retry_uploads(revision);
        };
        let Some(inbox) = &mut self.uploads.inbox else {
            return;
        };
        let tabs: HashSet<Uuid> = snapshot
            .sessions
            .iter()
            .flat_map(|session| &session.tabs)
            .filter_map(|tab| Uuid::parse_str(&tab.id.to_string()).ok())
            .collect();
        let retention = settings.upload_retention();
        let swept = if inbox.retention() == retention {
            Ok(())
        } else {
            inbox.set_retention(retention)
        }
        .and_then(|()| inbox.expire(&|tab| tabs.contains(&tab)));
        if let Err(error) = swept {
            eprintln!("Terminal upload cleanup failed; it will retry: {error}");
            return self.retry_uploads(revision);
        }
        let until_expiry = inbox
            .next_expiry()
            .map(|at| at.duration_since(SystemTime::now()).unwrap_or_default());
        let wait = until_expiry.map_or(SWEEP_INTERVAL, |wait| wait.min(SWEEP_INTERVAL));
        self.uploads.revision = Some(revision);
        self.uploads.next_sweep = Some(Instant::now() + wait);
    }
    fn retry_uploads(&mut self, revision: u64) {
        self.uploads.revision = Some(revision);
        self.uploads.next_sweep = Some(Instant::now() + SWEEP_INTERVAL);
    }
}
