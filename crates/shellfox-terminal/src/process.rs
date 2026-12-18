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

#[cfg(windows)]
pub const DETACHED_FLAGS: u32 =
    CREATE_NO_WINDOW | windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;

/// Isolate both the desktop host and any replacement UI from signals to
/// the launcher's process group. The caller still owns the standard streams.
pub fn detached_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = hidden_command(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(DETACHED_FLAGS);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and touches no parent state.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    command
}

#[cfg(all(test, unix))]
#[test]
fn detached_child_leads_its_own_session_and_process_group() {
    let mut child = detached_command("/bin/cat")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id() as libc::pid_t;
    // SAFETY: both calls only query the child, held open by its stdin.
    let ids = unsafe { (libc::getsid(pid), libc::getpgid(pid)) };
    assert!(child.wait().unwrap().success());
    assert_eq!(ids, (pid, pid));
}
