//! Puts the previous version back after a failed update.
//!
//! - Windows: Squirrel keeps `app-<previous>` beside the new version. The
//!   journal pins it, and the new Shellfox.exe forwards every start to it.
//! - macOS: the replaced bundle waits in the stage beside the app and is
//!   swapped back with the same two renames an install uses.
//! - Linux: apt keeps no copy, so the previous release's .deb is downloaded
//!   and installed as a downgrade.
use super::Platform;
use crate::update::journal::{Journal, Kept};
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use anyhow::Context;
use anyhow::Result;
#[cfg(target_os = "macos")]
use anyhow::ensure;
use std::path::PathBuf;
use tempfile::TempDir;

/// The previous version's verified package, for platforms that need one.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(in crate::update) struct Package {
    pub kept: Kept,
    pub work: TempDir,
}

impl Platform {
    pub fn restore_needs_package(&self) -> bool {
        #[cfg(target_os = "linux")]
        if matches!(self, Self::Deb { .. }) {
            return true;
        }
        false
    }
    /// Windows: the previous version's executable, if Squirrel kept it.
    pub fn previous_executable(&self, _journal: &Journal) -> Option<PathBuf> {
        match self {
            #[cfg(windows)]
            Self::Squirrel { updater } => Some(
                updater
                    .parent()?
                    .join(format!("app-{}", _journal.from))
                    .join("Shellfox.exe"),
            )
            .filter(|exe| exe.is_file()),
            _ => None,
        }
    }
    /// Restores `journal.from`. With `relaunch` it starts once this process exits.
    pub fn restore(
        &self,
        journal: &Journal,
        _package: Option<Package>,
        relaunch: bool,
    ) -> Result<()> {
        match self {
            #[cfg(windows)]
            Self::Squirrel { .. } => {
                let previous = self
                    .previous_executable(journal)
                    .with_context(|| format!("Shellfox {} is no longer installed", journal.from))?;
                if relaunch {
                    relaunch_after_exit(&previous, &[])?;
                }
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Self::Mac { bundle } => {
                let backup = journal
                    .backup
                    .as_deref()
                    .filter(|backup| backup.is_dir())
                    .with_context(|| format!("The Shellfox {} app was not kept", journal.from))?;
                let stage = backup.parent().context("Missing update stage")?;
                let incoming = stage.join("Shellfox.app");
                ensure!(!incoming.exists(), "The update stage is not empty");
                std::fs::rename(backup, &incoming)?;
                if let Err(error) = super::handoff::replace_bundle(bundle, stage) {
                    let _ = std::fs::rename(&incoming, backup);
                    return Err(error);
                }
                if relaunch {
                    relaunch_after_exit(
                        std::path::Path::new("/usr/bin/open"),
                        &[std::ffi::OsStr::new("-n"), bundle.as_os_str()],
                    )?;
                }
                Ok(())
            }
            #[cfg(target_os = "linux")]
            Self::Deb { .. } => {
                let package = _package.context("The previous Shellfox package is missing")?;
                let prepared = self.prepare(
                    package.kept.file,
                    &journal.from,
                    package.work,
                    package.kept.size,
                    &package.kept.sha256,
                )?;
                if relaunch {
                    prepared.handoff(true)
                } else {
                    prepared.install().map(drop)
                }
            }
            Self::Manual(reason) => anyhow::bail!("{reason}"),
        }
    }
}

/// Starts `program` after this process exits, so a single-instance launch
/// does not hand itself back to the process that is closing. Linux relaunches
/// from its install script instead.
#[cfg(any(windows, target_os = "macos"))]
fn relaunch_after_exit(program: &std::path::Path, args: &[&std::ffi::OsStr]) -> Result<()> {
    let pid = std::process::id().to_string();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        anyhow::ensure!(args.is_empty(), "Windows relaunch takes no arguments");
        let system =
            std::env::var_os("SystemRoot").context("Windows system root is unavailable")?;
        std::process::Command::new(
            PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        )
        .creation_flags(0x0800_0000)
        .env_remove("PSModulePath")
        .env("SHELLFOX_WAIT_PID", pid)
        .env("SHELLFOX_RELAUNCH", program)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Wait-Process -Id $env:SHELLFOX_WAIT_PID -Timeout 60 -ErrorAction SilentlyContinue; Start-Process -FilePath $env:SHELLFOX_RELAUNCH",
        ])
        .spawn()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        std::process::Command::new("/bin/sh")
            .process_group(0)
            .args([
                "-c",
                "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; shift; exec \"$@\"",
                "sh",
            ])
            .arg(pid)
            .arg(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::update::journal::Phase;

    #[test]
    fn squirrel_keeps_the_previous_version_to_go_back_to() {
        let root = tempfile::tempdir().unwrap();
        let platform = Platform::Squirrel {
            updater: root.path().join("Update.exe"),
        };
        let journal = Journal {
            from: "1.0.0".parse().unwrap(),
            to: "1.1.0".parse().unwrap(),
            phase: Phase::Installing,
            reason: None,
            backup: None,
            package: None,
            attempts: 0,
        };
        assert_eq!(platform.previous_executable(&journal), None);
        assert!(platform.restore(&journal, None, false).is_err());
        let previous = root.path().join("app-1.0.0/Shellfox.exe");
        std::fs::create_dir_all(previous.parent().unwrap()).unwrap();
        std::fs::write(&previous, b"").unwrap();
        assert_eq!(platform.previous_executable(&journal), Some(previous));
        platform.restore(&journal, None, false).unwrap();
    }
}
