//! How the desktop host process is spawned on each OS.

use shellfox_terminal::process::detached_command;
use std::{ffi::OsString, path::Path, process::Command};

pub(super) fn direct(cli: &Path, arguments: &[OsString]) -> Command {
    let mut command = detached_command(cli);
    command.args(arguments);
    command
}

#[cfg(windows)]
/// A launcher may put the UI in a kill-on-close job. If it disallows
/// breakaway, the caller retries with just the separate process group.
pub(super) fn scope(cli: &Path, arguments: &[OsString]) -> Option<Command> {
    use shellfox_terminal::process::DETACHED_FLAGS;
    use std::os::windows::process::CommandExt;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let mut command = direct(cli, arguments);
    command.creation_flags(DETACHED_FLAGS | CREATE_BREAKAWAY_FROM_JOB);
    Some(command)
}

/// Linux: a transient scope of its own with OOMPolicy=continue, so an OOM
/// kill of the UI (whose app scope systemd may stop) leaves the host alone.

#[cfg(target_os = "linux")]
pub(super) fn scope(cli: &Path, arguments: &[OsString]) -> Option<Command> {
    let runner = Path::new("/usr/bin/systemd-run");
    // systemd-run may expand `$` in arguments; keep such paths direct.
    let plain = std::iter::once(cli.as_os_str())
        .chain(arguments.iter().map(OsString::as_os_str))
        .all(|argument| !argument.as_encoded_bytes().contains(&b'$'));
    if !plain || !runner.is_file() {
        return None;
    }
    let mut command = detached_command(runner);
    command
        .args(scope_arguments(&uuid::Uuid::new_v4()))
        .arg(cli)
        .args(arguments);
    Some(command)
}

#[cfg(target_os = "linux")]
pub(super) fn scope_arguments(unit: &uuid::Uuid) -> Vec<String> {
    vec![
        "--user".into(),
        "--scope".into(),
        "--quiet".into(),
        "--collect".into(),
        format!("--unit=shellfox-host-{unit}"),
        "--description=Shellfox host".into(),
        "--property=OOMPolicy=continue".into(),
        "--".into(),
    ]
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(super) fn scope(_cli: &Path, _arguments: &[OsString]) -> Option<Command> {
    None
}
