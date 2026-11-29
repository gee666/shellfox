//! Test runs (`SHELLFOX_TEST_NO_FOCUS=1`, and unit tests) open windows that
//! never activate, so they cannot take focus from the user's desktop.
use gpui::Window;

pub(crate) fn unfocused() -> bool {
    cfg!(test) || shellfox_service::no_focus::requested()
}

/// `Window::activate_window`, which on Windows forces the foreground window,
/// skipped in unfocused runs.
pub(crate) fn activate(window: &Window) {
    if !unfocused() {
        window.activate_window();
    }
}
