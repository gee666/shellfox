//! Shared fixtures for tests. Only ever a dev-dependency.
pub mod native_metadata;

use std::{ffi::OsStr, process::Command};

/// Keep it in any flags that replace a hidden command's creation flags.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new` for test processes. On Windows the child gets no console
/// window, so a test run cannot flash windows or take focus from the user.
/// Same as `shellfox_terminal::process::hidden_command`, kept here so tests of
/// crates without that dependency share one helper.
pub fn hidden_command(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
