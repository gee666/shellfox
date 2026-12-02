//! Background helper processes that never open a console window.
use std::{ffi::OsStr, process::Command};

/// Gives a console child a hidden console instead of a new window. Keep it in
/// any flags that replace a hidden command's creation flags.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new` for helpers such as cmd, PowerShell, wsl.exe, git or
/// shellfox-cli. On Windows the child gets no console window, so a process
/// without a console (the desktop, a detached host) cannot flash one or take
/// focus. Elsewhere it is plain `Command::new`.
///
/// Not for a child that must share the user's console, such as a foreground
/// script that Ctrl+C has to reach. For tokio, convert with
/// `tokio::process::Command::from`.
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
