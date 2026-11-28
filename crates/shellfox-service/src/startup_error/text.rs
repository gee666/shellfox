//! What the user reads: what went wrong, then what to do.
use super::{StartupError, UnsupportedReason};

/// How many unexpected items a one-line message names.
const LISTED: usize = 5;

impl StartupError {
    pub fn message(&self) -> String {
        match self {
            Self::DataDirUnexpectedItems { root, items } => format!(
                "The Shellfox data folder {} contains {} Shellfox did not create: {}. Nothing was changed.",
                root.display(),
                if items.len() == 1 { "an item" } else { "items" },
                listed(items)
            ),
            Self::DataDirLinked { path } => format!(
                "The Shellfox data folder path {} is a link, junction or alias.",
                path.display()
            ),
            Self::DataDirItemInvalid { root, item } => format!(
                "{item} in the Shellfox data folder {} is a link, has the wrong type or is not private.",
                root.display()
            ),
            Self::DataDirUnsupported { path, reason } => {
                let what = match reason {
                    UnsupportedReason::DriveRoot => "is a drive root",
                    UnsupportedReason::NotLocal => "is a network or device path",
                    UnsupportedReason::NotAbsolute => "is not an absolute path",
                    UnsupportedReason::NotAFolder => "is a file, not a folder",
                };
                format!("The Shellfox data folder {} {what}.", path.display())
            }
            Self::DataDirUnsafeParent { path } => format!(
                "{}, a parent of the Shellfox data folder, belongs to another user or others can write to it.",
                path.display()
            ),
            Self::DataDirNotPrivate { path, detail } => format!(
                "Shellfox could not make its data folder {} private: {detail}.",
                path.display()
            ),
            Self::DataDirInaccessible { path, detail } => format!(
                "Shellfox cannot open its data folder {}: {detail}.",
                path.display()
            ),
            Self::DataDirChanged { path } => format!(
                "The Shellfox data folder {} changed while Shellfox was starting.",
                path.display()
            ),
            Self::HostAlreadyRunning { root } => format!(
                "Another Shellfox host already uses {}.",
                root.display()
            ),
            Self::OtherVersionRunning => "A different Shellfox version is still running.".into(),
            Self::InstallBroken { path, detail } => format!(
                "{} is missing or does not match this Shellfox build: {detail}.",
                path.display()
            ),
            Self::StorageNewer { path } => format!(
                "The Shellfox database {} was written by a newer Shellfox version. Nothing was changed.",
                path.display()
            ),
            Self::StorageFailed { path, detail } => format!(
                "The Shellfox database {} could not be opened: {detail}.",
                path.display()
            ),
            Self::EndpointFailed { path, detail } => format!(
                "Shellfox could not open its local connection in {}: {detail}.",
                path.display()
            ),
            Self::RemoteFailed { detail } => format!("Remote access could not start: {detail}."),
            Self::CleanupPending { root } => format!(
                "The previous Shellfox host of {} has not finished closing.",
                root.display()
            ),
            Self::Internal { detail, .. } => format!("Shellfox could not start: {detail}."),
        }
    }

    /// What to do next. The desktop and `host run` add their own buttons or
    /// exact command for `RepairDataDir`.
    pub fn advice(&self) -> String {
        match self {
            Self::DataDirUnexpectedItems { root, .. } => format!(
                "Move them aside to {}-unexpected-<time> or delete them, then start again. If this is not a Shellfox folder, choose another data folder instead.",
                root.display()
            ),
            Self::DataDirLinked { .. } => {
                "Point Shellfox at the real folder, or replace the link with a folder.".into()
            }
            Self::DataDirItemInvalid { .. } => {
                "Replace it with the real file or folder, or move it out, then start again.".into()
            }
            Self::DataDirUnsupported { .. } => {
                "Choose a folder on a local disk, such as the default data folder.".into()
            }
            Self::DataDirUnsafeParent { .. } => {
                "Make your user its owner and remove write access for others (chmod go-w), or choose another data folder.".into()
            }
            Self::DataDirNotPrivate { path, .. } => format!(
                "Make sure your user owns {} and everything in it, then start again.",
                path.display()
            ),
            Self::DataDirInaccessible { .. } => {
                "Make sure your user can open the folder, then start again.".into()
            }
            Self::DataDirChanged { .. } => {
                "Start again. If this repeats, check what else changes the folder.".into()
            }
            Self::HostAlreadyRunning { .. } => {
                "Use the running host, or stop it with shellfox host stop first.".into()
            }
            Self::OtherVersionRunning => "Close it, then start again.".into(),
            Self::InstallBroken { .. } => "Reinstall Shellfox.".into(),
            Self::StorageNewer { .. } => "Install that Shellfox version or newer.".into(),
            Self::StorageFailed { .. } => {
                "Check free disk space and that no other program holds the file, then start again."
                    .into()
            }
            Self::EndpointFailed { .. } => {
                "Start again. If this repeats, sign out and back in.".into()
            }
            Self::RemoteFailed { .. } => {
                "Check the remote access settings and network, then start again.".into()
            }
            Self::CleanupPending { .. } => "Wait a moment, then start again.".into(),
            Self::Internal { logs, .. } => format!(
                "Start again. If this repeats, report it with the logs in {}.",
                logs.display()
            ),
        }
    }
}

fn listed(items: &[String]) -> String {
    let mut text = items
        .iter()
        .take(LISTED)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if items.len() > LISTED {
        text.push_str(&format!(" and {} more", items.len() - LISTED));
    }
    text
}
