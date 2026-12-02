//! What the last update did, kept beside the desktop settings (never in the
//! host data directory, whose contents the host checks at every start).
//!
//! The old version writes `Installing` before it hands over to the installer.
//! The new version's first start is the health check: a ready host clears the
//! journal, and a failed start rolls back and leaves `RolledBack` behind, so
//! the previous version can explain what happened and skip that release.
use anyhow::{Context, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Phase {
    Installing,
    RolledBack,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Journal {
    pub from: Version,
    pub to: Version,
    pub phase: Phase,
    /// Why `to` was rolled back, in the words shown to the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// macOS keeps the replaced app bundle here until `to` has started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<PathBuf>,
    /// Linux keeps the replaced version's verified .deb here until `to` has started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<Kept>,
    /// Launches of `to` that neither reached a ready host nor explained why;
    /// see `first_start`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempts: u32,
}
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// A downloaded release file and the size and SHA-256 it was verified against.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Kept {
    pub file: PathBuf,
    pub size: u64,
    pub sha256: String,
}

/// `<data root>.desktop/update`: downloads and the journal.
pub(crate) fn directory(desktop_dir: &Path) -> PathBuf {
    desktop_dir.join("update")
}
/// The default installation's desktop directory, for `shellfox update`,
/// which takes no data directory.
pub(crate) fn default_desktop_dir() -> Result<PathBuf> {
    let root = shellfox_service::app_paths::default_data_root()?;
    let mut name = root.file_name().context("data root")?.to_os_string();
    name.push(".desktop");
    Ok(root.with_file_name(name))
}
fn file(desktop_dir: &Path) -> PathBuf {
    directory(desktop_dir).join("state.json")
}

/// A missing or unreadable journal is no journal: it must never stop a start.
pub(crate) fn load(desktop_dir: &Path) -> Option<Journal> {
    let bytes = fs::read(file(desktop_dir)).ok()?;
    serde_json::from_slice(&bytes)
        .inspect_err(|error| eprintln!("Ignoring unreadable update state: {error}"))
        .ok()
}

pub(crate) fn save(desktop_dir: &Path, journal: &Journal) -> Result<()> {
    let directory = directory(desktop_dir);
    fs::create_dir_all(&directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
    serde_json::to_writer_pretty(&mut temporary, journal)?;
    temporary.as_file().sync_all()?;
    temporary.persist(file(desktop_dir))?;
    Ok(())
}

pub(crate) fn clear(desktop_dir: &Path) {
    let _ = fs::remove_file(file(desktop_dir));
}

impl Journal {
    /// The first start of `current` after an update that has not proved itself yet.
    pub fn unproven(&self, current: &Version) -> bool {
        self.phase == Phase::Installing && self.to == *current
    }
    /// `current` is the version that was restored after `to` failed.
    pub fn restored(&self, current: &Version) -> bool {
        self.phase == Phase::RolledBack && self.from == *current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal(phase: Phase) -> Journal {
        Journal {
            from: Version::new(1, 0, 0),
            to: Version::new(1, 1, 0),
            phase,
            reason: None,
            backup: None,
            package: None,
            attempts: 0,
        }
    }

    #[test]
    fn round_trips_and_ignores_damage() {
        let scratch = tempfile::tempdir().unwrap();
        assert_eq!(load(scratch.path()), None);
        let saved = journal(Phase::Installing);
        save(scratch.path(), &saved).unwrap();
        assert_eq!(load(scratch.path()), Some(saved));
        fs::write(file(scratch.path()), b"{").unwrap();
        assert_eq!(load(scratch.path()), None);
        clear(scratch.path());
        assert!(!file(scratch.path()).exists());
    }

    #[test]
    fn knows_which_version_it_describes() {
        let installing = journal(Phase::Installing);
        assert!(installing.unproven(&Version::new(1, 1, 0)));
        assert!(!installing.unproven(&Version::new(1, 0, 0)));
        let rolled_back = journal(Phase::RolledBack);
        assert!(rolled_back.restored(&Version::new(1, 0, 0)));
        assert!(!rolled_back.unproven(&Version::new(1, 1, 0)));
    }
}
