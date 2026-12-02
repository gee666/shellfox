//! What `plan` refuses in a data root, and the repair the user agreed to:
//! move the unexpected entries aside, or delete them. Repair changes no
//! permissions; the start that follows makes the root private as usual.
use super::root_entries::{classify, Entry, Kind};
use crate::startup_error::{RepairAction, RepairReport, StartupError};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(crate) struct RootScan {
    /// Sorted names `plan` refuses for an owner.
    pub unexpected: Vec<String>,
    /// A listed entry that is a link or has the wrong type.
    pub invalid: Option<String>,
}

pub(crate) fn scan_root(root: &Path) -> Result<RootScan> {
    let inaccessible = |error: std::io::Error| StartupError::DataDirInaccessible {
        path: root.into(),
        detail: error.to_string(),
    };
    let mut scan = RootScan {
        unexpected: Vec::new(),
        invalid: None,
    };
    for entry in std::fs::read_dir(root).map_err(inaccessible)? {
        let entry = entry.map_err(inaccessible)?;
        let name = entry.file_name();
        match classify(&name) {
            Entry::Known(kind) => {
                if scan.invalid.is_none()
                    && super::reject_links(&entry.path(), kind == Kind::Directory).is_err()
                {
                    scan.invalid = Some(name.to_string_lossy().into_owned());
                }
            }
            Entry::Ignored => {}
            Entry::Unexpected => scan.unexpected.push(name.to_string_lossy().into_owned()),
        }
    }
    scan.unexpected.sort();
    Ok(scan)
}

/// Moves or deletes the root's unexpected entries among `agreed`, the names
/// the user was shown. An entry that appeared since is left for the next
/// start to report. A root path that is itself a link, or a missing root, is
/// left alone. Links among the entries are moved or deleted as links; their
/// targets are never touched.
pub(crate) fn repair_root(
    data: &Path,
    action: RepairAction,
    agreed: &[String],
) -> Result<RepairReport> {
    let failed = |error: anyhow::Error| {
        StartupError::tag(error, |error| StartupError::DataDirInaccessible {
            path: data.into(),
            detail: crate::startup_error::detail(error),
        })
    };
    repair_agreed(data, action, agreed).map_err(failed)
}

fn repair_agreed(data: &Path, action: RepairAction, agreed: &[String]) -> Result<RepairReport> {
    let root = super::HostRoot::inspect(data)?;
    if !root.exists() {
        return Ok(RepairReport::default());
    }
    let path = root.path().to_owned();
    let mut items = Vec::new();
    for entry in std::fs::read_dir(&path)? {
        let name = entry?.file_name();
        // Compared as shown: `scan_root` reports names lossily.
        if classify(&name) == Entry::Unexpected
            && agreed.iter().any(|item| *item == name.to_string_lossy())
        {
            items.push(name);
        }
    }
    items.sort();
    let mut report = RepairReport {
        items: items
            .iter()
            .map(|name| name.to_string_lossy().into_owned())
            .collect(),
        moved_to: None,
    };
    if items.is_empty() {
        return Ok(report);
    }
    match action {
        RepairAction::Move => {
            let aside = create_aside(&path)?;
            for name in &items {
                std::fs::rename(path.join(name), aside.join(name))?;
            }
            report.moved_to = Some(aside);
        }
        RepairAction::Delete => {
            for name in &items {
                delete(&path.join(name))?;
            }
        }
    }
    root.revalidate()?;
    Ok(report)
}

/// `<root>-unexpected-<local time>` beside the root. Shellfox never looks in it.
fn create_aside(root: &Path) -> Result<PathBuf> {
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let aside = root.with_file_name(format!("{name}-unexpected-{stamp}{suffix}"));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&aside) {
            Ok(()) => return Ok(aside),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    anyhow::bail!(
        "No free name for the moved-aside folder beside {}",
        root.display()
    )
}

fn delete(path: &Path) -> Result<()> {
    let info = std::fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let link = info.file_type().is_symlink() || {
        use std::os::windows::fs::MetadataExt;
        info.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let link = info.file_type().is_symlink();
    if link {
        // A directory link or junction is removed as a directory on Windows.
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&info) & 0x10 != 0 {
            return Ok(std::fs::remove_dir(path)?);
        }
        return Ok(std::fs::remove_file(path)?);
    }
    if info.is_dir() {
        // Does not follow links inside the tree.
        Ok(std::fs::remove_dir_all(path)?)
    } else {
        Ok(std::fs::remove_file(path)?)
    }
}
