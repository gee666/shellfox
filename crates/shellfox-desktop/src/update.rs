//! Desktop update worker. The GUI never accepts asset URLs or installer commands.
pub(crate) mod after_update;
mod check;
pub(crate) mod cli;
mod feed;
pub(crate) mod first_start;
mod journal;
mod platform;
mod previous;

pub(crate) mod view;
use anyhow::Result;
use platform::Prepared;
use semver::Version;
use shellfox_service::update_download::Failure;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

pub(crate) use feed::RELEASES;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Problem {
    ReleaseCheck,
    Download(Failure),
    /// This release was installed, did not start and was rolled back.
    RolledBack {
        reason: String,
    },
}
impl Problem {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::ReleaseCheck => {
                "Could not check the latest release. Try the download again when connected.".into()
            }
            Self::Download(failure) => failure.message().into(),
            Self::RolledBack { reason } => format!(
                "This version did not start ({reason}), so Shellfox went back. Download it to try again."
            ),
        }
    }
}

fn current() -> Version {
    env!("SHELLFOX_VERSION").parse().expect("product version")
}

#[derive(Clone, Debug)]
pub(crate) enum Notice {
    Available {
        version: Version,
        reason: Option<&'static str>,
        error: Option<Problem>,
    },
    Downloading {
        version: Version,
        received: u64,
        total: u64,
    },
    Ready,
}
#[derive(Default)]
struct State {
    preference: Option<bool>,
    manual_download: bool,
    manual_close: bool,
    /// "install and restart" was pressed; the worker first makes sure the
    /// staged update is still the latest release.
    install_requested: bool,
    /// The staged update was verified for a requested install.
    install_ready: bool,
    phase: Option<Notice>,
    prepared: Option<Prepared>,
    final_close: Option<bool>,
    serial: u64,
}
impl State {
    /// Returns the new serial, or None when only download progress moved within
    /// the same percent, which the notice doesn't show.
    fn publish(&mut self, notice: Option<Notice>) -> Option<u64> {
        let visible = !matches!(
            (&self.phase, &notice),
            (
                Some(Notice::Downloading { version: old, received: before, total }),
                Some(Notice::Downloading { version, received, total: size }),
            ) if old == version && total == size
                && percent(*before, *total) == percent(*received, *size)
        );
        self.phase = notice;
        visible.then(|| {
            self.serial = self.serial.wrapping_add(1);
            self.serial
        })
    }
}
fn percent(received: u64, total: u64) -> u64 {
    (received.min(total) * 100).checked_div(total).unwrap_or(0)
}
#[derive(Default)]
struct Worker {
    state: Mutex<State>,
    wake: Notify,
    /// The notice serial; the UI awaits changes instead of polling.
    changes: tokio::sync::watch::Sender<u64>,
}
impl Worker {
    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn publish(&self, notice: Option<Notice>, update: impl FnOnce(&mut State)) {
        if let Some(serial) = self.with(|state| {
            update(state);
            state.publish(notice)
        }) {
            self.changes.send_replace(serial);
        }
    }
}

pub(crate) struct RestartRequest(Arc<Worker>);
impl Drop for RestartRequest {
    fn drop(&mut self) {
        self.0.with(|state| state.manual_close = false);
    }
}

pub(crate) struct Updater {
    worker: Arc<Worker>,
    runtime: Option<tokio::runtime::Runtime>,
    desktop_dir: PathBuf,
}
impl Updater {
    pub fn start(desktop_dir: PathBuf) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let worker = Arc::new(Worker::default());
        runtime.spawn(check::run(worker.clone(), current(), desktop_dir.clone()));
        Ok(Self {
            worker,
            runtime: Some(runtime),
            desktop_dir,
        })
    }
    pub fn preference(&self, enabled: bool) {
        let changed = self
            .worker
            .with(|s| s.preference.replace(enabled) != Some(enabled));
        if changed {
            self.worker.wake.notify_one();
        }
    }
    pub fn request_download(&self) {
        self.worker.with(|s| {
            if matches!(&s.phase, Some(Notice::Available { reason: None, .. })) {
                s.manual_download = true;
            }
        });
        self.worker.wake.notify_one();
    }
    pub fn notice(&self) -> Option<Notice> {
        self.worker.with(|s| s.phase.clone())
    }
    pub fn notice_snapshot(&self) -> (u64, Option<Notice>) {
        self.worker.with(|s| (s.serial, s.phase.clone()))
    }
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.worker.changes.subscribe()
    }
    pub fn install_pending(&self) -> bool {
        self.worker.with(|state| {
            state.manual_close
                || state.install_requested
                || state.install_ready
                || state.final_close.is_some()
        })
    }
    /// Asks the worker to replace the staged update with a newer release, if
    /// one was published since, before the restart.
    pub fn request_install(&self) {
        let accepted = self.worker.with(|state| {
            let idle = !state.manual_close && !state.install_requested && !state.install_ready;
            if idle && matches!(state.phase, Some(Notice::Ready)) {
                state.install_requested = true;
            }
            state.install_requested
        });
        if accepted {
            self.worker.wake.notify_one();
        }
    }
    /// True once for a requested install whose staged update is the latest.
    pub fn take_install(&self) -> bool {
        self.worker.with(|state| {
            std::mem::take(&mut state.install_ready) && matches!(state.phase, Some(Notice::Ready))
        })
    }
    pub fn request_restart(&self) -> Option<RestartRequest> {
        let accepted = self.worker.with(|state| {
            if state.manual_close || !matches!(state.phase, Some(Notice::Ready)) {
                return false;
            }
            state.manual_close = true;
            true
        });
        accepted.then(|| RestartRequest(self.worker.clone()))
    }
    pub fn confirm_close(&self, restart: bool) {
        self.worker.with(|s| {
            if s.prepared.is_some() && (restart || s.preference == Some(true)) {
                s.final_close = Some(restart);
            }
        });
    }
    pub fn install_on_exit(&self) -> Result<()> {
        let prepared = self
            .worker
            .with(|s| s.final_close.take().zip(s.prepared.take()));
        if let Some((restart, staged)) = prepared {
            let started = after_update::record(&self.desktop_dir, &staged).and_then(|()| {
                staged
                    .handoff(restart)
                    .inspect_err(|_| journal::clear(&self.desktop_dir))
            });
            if let Err(error) = &started
                && restart
            {
                crate::native_dialog::alert(&format!(
                    "The update could not start: {error}\n\nShellfox keeps this version and offers the update again."
                ));
            }
            started?;
        }
        Ok(())
    }
}
impl Drop for Updater {
    fn drop(&mut self) {
        // A slow or blocked download must not prevent a normal quit.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_window_can_request_restart_until_cancel_or_completion() {
        let updater = Updater {
            worker: Arc::new(Worker::default()),
            runtime: None,
            desktop_dir: PathBuf::new(),
        };
        assert!(updater.request_restart().is_none());
        updater.worker.publish(Some(Notice::Ready), |_| {});
        let first = updater.request_restart().expect("first confirmation");
        assert!(updater.request_restart().is_none());
        drop(first);
        assert!(updater.request_restart().is_some());
    }

    #[test]
    fn a_requested_install_waits_for_the_worker_and_is_taken_once() {
        let updater = Updater {
            worker: Arc::new(Worker::default()),
            runtime: None,
            desktop_dir: PathBuf::new(),
        };
        updater.request_install();
        assert!(!updater.install_pending());
        updater.worker.publish(Some(Notice::Ready), |_| {});
        updater.request_install();
        assert!(updater.install_pending());
        assert!(!updater.take_install());
        updater.worker.publish(Some(Notice::Ready), |s| {
            s.install_requested = false;
            s.install_ready = true;
        });
        assert!(updater.take_install());
        assert!(!updater.take_install());
        assert!(!updater.install_pending());
    }
}
