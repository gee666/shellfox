//! Shared fixtures for tests. Only ever a dev-dependency.
pub mod native_metadata;

use std::{ffi::OsStr, path::Path, process::Command};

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

/// Creates an executable script that a test then runs. Another process writes it: if this
/// one held it open for writing while another test thread forks, the fork would inherit
/// that handle and running the script would fail with "Text file busy".
#[cfg(unix)]
pub fn write_script(path: &Path, text: &str) {
    let written = hidden_command("/bin/sh")
        .args([
            "-c",
            "rm -f \"$1\" && printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"",
            "sh",
        ])
        .arg(path)
        .arg(text)
        .status()
        .unwrap();
    assert!(written.success(), "Could not write {}", path.display());
}
/// Windows runs no script directly; an interpreter reads this one.
#[cfg(not(unix))]
pub fn write_script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}
