//! On Linux, a display crash can end the entire graphical login, including
//! signals to the UI. Only an explicit window close or Quit stops its host.
//! macOS power-off and Windows WM_ENDSESSION still close the whole app.
use crate::{app_host::AppHost, root::Root};
use gpui::App;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::oneshot;

static ENDING: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

/// Whether the OS request authorizes closing the shells too.
pub(crate) fn requested() -> bool {
    ENDING.load(Ordering::SeqCst) && !cfg!(target_os = "linux")
}

#[cfg(unix)]
fn request() {
    ENDING.store(true, Ordering::SeqCst);
    if let Some(asked) = ASKED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
    {
        let _ = asked.send(());
    }
}

/// A Linux session signal quits the UI without entering the window close path.
pub(crate) fn watch(cx: &mut App) {
    let (sender, asked) = oneshot::channel();
    *ASKED.lock().unwrap_or_else(|error| error.into_inner()) = Some(sender);
    listen();
    let executor = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        if asked.await.is_err() {
            return;
        }
        if !requested() {
            let _ = cx.update(crate::app_exit::quit);
            return;
        }
        let _ = cx.update(close_windows);
        // An unsaved file or a stuck close must not hold up a logout.
        executor.timer(Duration::from_secs(10)).await;
        let _ = cx.update(crate::app_exit::quit);
    })
    .detach();
}

/// One window's system-end close is a Quit for every window (root_close_prompt.rs).
fn close_windows(cx: &mut App) {
    let Some(root) = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<Root>())
    else {
        return crate::app_exit::quit(cx);
    };
    let _ = root.update(cx, |root, window, cx| {
        if root.close(window, cx) {
            window.remove_window();
        }
    });
}

/// Runs once as the app ends (app_exit.rs).
pub(crate) fn finish(host: &AppHost) {
    if !requested()
        || host.is_external()
        || host.is_stopped().unwrap_or(true)
        || crate::host_process::quit_announced()
    {
        return;
    }
    let stopped = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(anyhow::Error::from)
        .and_then(|runtime| runtime.block_on(host.stop_for_system_end()));
    if let Err(error) = stopped {
        eprintln!("Shellfox host stop at session end failed: {error:#}");
    }
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod signals;

/// Windows windows see WM_ENDSESSION themselves.
fn listen() {
    #[cfg(unix)]
    signals::listen(request);
    #[cfg(target_os = "macos")]
    macos::listen(request);
}
