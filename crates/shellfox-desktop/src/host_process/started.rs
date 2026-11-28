//! The host process this UI started, kept for its life: its stdin carries the
//! quit byte, and its handle lets the UI wait for or kill it.
use shellfox_service::local::LocalBootstrap;
use std::{
    io::Write,
    process::ChildStdin,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// The host this UI started. Its stdin stays open for this process's life.
static STARTED: Mutex<Option<Started>> = Mutex::new(None);
struct Started {
    stdin: ChildStdin,
    child: std::process::Child,
}
static QUITTING: AtomicBool = AtomicBool::new(false);

pub(super) fn keep(stdin: ChildStdin, child: std::process::Child) {
    *STARTED.lock().unwrap_or_else(|error| error.into_inner()) = Some(Started { stdin, child });
}

/// Call once this UI's Stop was admitted, and on any other deliberate exit,
/// so the host does not take the UI's exit for a crash and relaunch it.
pub(crate) fn announce_quit() {
    QUITTING.store(true, Ordering::SeqCst);
    if let Some(started) = STARTED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
    {
        let _ = started
            .stdin
            .write_all(&[LocalBootstrap::DESKTOP_HOST_QUIT]);
        let _ = started.stdin.flush();
    }
}

/// This UI is stopping its host, so the host's end is expected.
pub(crate) fn quit_announced() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// Whether this UI started the host process it is attached to.
pub(crate) fn started_host() -> bool {
    STARTED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_some()
}

/// Waits for the host this UI started to exit. False if it is still running,
/// or if this UI did not start it.
pub(crate) fn wait_started_exit(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let exited = match STARTED
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_mut()
        {
            Some(started) => !matches!(started.child.try_wait(), Ok(None)),
            None => return false,
        };
        if exited {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Ends a host this UI started but could not reach: no shell can be in it.
pub(super) fn stop_started(grace: Duration) {
    announce_quit();
    if !wait_started_exit(grace) {
        kill_started();
    }
}

/// Kills a host this UI started: one it could not reach, or a hung one the
/// user chose to restart. No-op for a host this UI didn't start.
pub(crate) fn kill_started() {
    if let Some(started) = STARTED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
    {
        let _ = started.child.kill();
        let _ = started.child.wait();
    }
}
