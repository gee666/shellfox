//! Why a Shellfox host did not start, and what the user can do about it.
//!
//! Every variant has a stable `code()` and carries the facts its message
//! needs. The desktop host prints it as one stdout line (`LINE_PREFIX` + JSON)
//! that the UI parses back with `from_line`; `host run`/`host serve` print the
//! same line on stderr and exit with `EXIT_CODE`.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[cfg(test)]
mod tests;
mod text;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "code",
    rename_all = "SCREAMING_SNAKE_CASE",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StartupError {
    /// Entries Shellfox did not create. Nothing was changed.
    DataDirUnexpectedItems {
        root: PathBuf,
        items: Vec<String>,
    },
    /// The data folder or one of its parents is a link, junction or alias.
    DataDirLinked {
        path: PathBuf,
    },
    /// A Shellfox entry of the data folder is a link, has the wrong type or is not private.
    DataDirItemInvalid {
        root: PathBuf,
        item: String,
    },
    DataDirUnsupported {
        path: PathBuf,
        reason: UnsupportedReason,
    },
    /// A parent another user owns or can write to (Unix).
    DataDirUnsafeParent {
        path: PathBuf,
    },
    DataDirNotPrivate {
        path: PathBuf,
        detail: String,
    },
    DataDirInaccessible {
        path: PathBuf,
        detail: String,
    },
    DataDirChanged {
        path: PathBuf,
    },
    HostAlreadyRunning {
        root: PathBuf,
    },
    OtherVersionRunning,
    /// A missing or altered helper or CLI binary.
    InstallBroken {
        path: PathBuf,
        detail: String,
    },
    StorageNewer {
        path: PathBuf,
    },
    StorageFailed {
        path: PathBuf,
        detail: String,
    },
    EndpointFailed {
        path: PathBuf,
        detail: String,
    },
    RemoteFailed {
        detail: String,
    },
    CleanupPending {
        root: PathBuf,
    },
    Internal {
        detail: String,
        logs: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnsupportedReason {
    DriveRoot,
    NotLocal,
    NotAbsolute,
    NotAFolder,
}

/// What resolves the error. `RepairDataDir` is offered in place by the
/// desktop and `host run`; the others need the user outside Shellfox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Recovery {
    RepairDataDir,
    FixDataDir,
    StopOtherHost,
    Reinstall,
    Retry,
}

/// The user's answer to `DataDirUnexpectedItems`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RepairAction {
    /// Into `<root>-unexpected-<time>` beside the root. Reversible.
    Move,
    Delete,
}
impl RepairAction {
    /// Selection flag of `shellfox-cli`, as `--repair-data-dir=move` or
    /// `--repair-data-dir move`.
    pub const FLAG: &'static str = "--repair-data-dir";
    pub fn name(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Delete => "delete",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "move" => Some(Self::Move),
            "delete" => Some(Self::Delete),
            _ => None,
        }
    }
}

/// What a repair did. `moved_to` is set for `Move` when anything moved.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RepairReport {
    pub items: Vec<String>,
    pub moved_to: Option<PathBuf>,
}

const MAX_LINE: usize = 64 * 1024;
const MAX_ITEMS: usize = 1000;
const MAX_TEXT: usize = 4096;

impl StartupError {
    /// Exit status of a host start that failed with a typed error. 1 stays
    /// every other failure, 2 invalid arguments.
    pub const EXIT_CODE: i32 = 3;
    pub const LINE_PREFIX: &'static str = "shellfox-startup-error ";

    pub fn code(&self) -> &'static str {
        match self {
            Self::DataDirUnexpectedItems { .. } => "DATA_DIR_UNEXPECTED_ITEMS",
            Self::DataDirLinked { .. } => "DATA_DIR_LINKED",
            Self::DataDirItemInvalid { .. } => "DATA_DIR_ITEM_INVALID",
            Self::DataDirUnsupported { .. } => "DATA_DIR_UNSUPPORTED",
            Self::DataDirUnsafeParent { .. } => "DATA_DIR_UNSAFE_PARENT",
            Self::DataDirNotPrivate { .. } => "DATA_DIR_NOT_PRIVATE",
            Self::DataDirInaccessible { .. } => "DATA_DIR_INACCESSIBLE",
            Self::DataDirChanged { .. } => "DATA_DIR_CHANGED",
            Self::HostAlreadyRunning { .. } => "HOST_ALREADY_RUNNING",
            Self::OtherVersionRunning => "OTHER_VERSION_RUNNING",
            Self::InstallBroken { .. } => "INSTALL_BROKEN",
            Self::StorageNewer { .. } => "STORAGE_NEWER",
            Self::StorageFailed { .. } => "STORAGE_FAILED",
            Self::EndpointFailed { .. } => "ENDPOINT_FAILED",
            Self::RemoteFailed { .. } => "REMOTE_FAILED",
            Self::CleanupPending { .. } => "CLEANUP_PENDING",
            Self::Internal { .. } => "INTERNAL",
        }
    }
    /// True when the cause is the machine or the data, not the installed
    /// build: the user fixes it in place and a rollback would not help. The
    /// remote helper's start is the build's own: the user cannot reach its
    /// settings while the host is down.
    pub fn recoverable(&self) -> bool {
        !matches!(
            self,
            Self::InstallBroken { .. }
                | Self::StorageFailed { .. }
                | Self::EndpointFailed { .. }
                | Self::RemoteFailed { .. }
                | Self::Internal { .. }
        )
    }
    pub fn recovery(&self) -> Recovery {
        match self {
            Self::DataDirUnexpectedItems { .. } => Recovery::RepairDataDir,
            Self::DataDirLinked { .. }
            | Self::DataDirItemInvalid { .. }
            | Self::DataDirUnsupported { .. }
            | Self::DataDirUnsafeParent { .. }
            | Self::DataDirNotPrivate { .. }
            | Self::DataDirInaccessible { .. } => Recovery::FixDataDir,
            Self::HostAlreadyRunning { .. } | Self::OtherVersionRunning => Recovery::StopOtherHost,
            Self::InstallBroken { .. } | Self::StorageNewer { .. } => Recovery::Reinstall,
            Self::DataDirChanged { .. }
            | Self::StorageFailed { .. }
            | Self::EndpointFailed { .. }
            | Self::RemoteFailed { .. }
            | Self::CleanupPending { .. }
            | Self::Internal { .. } => Recovery::Retry,
        }
    }
    /// The typed error closest to the top of `error`'s chain, if any: an
    /// anyhow context or root, or a plain source under another error.
    pub fn find(error: &anyhow::Error) -> Option<&Self> {
        error
            .downcast_ref::<Self>()
            .or_else(|| error.chain().find_map(|cause| cause.downcast_ref::<Self>()))
    }
    /// `find`, or `Internal` with the whole chain as its detail.
    pub fn of(error: &anyhow::Error, logs: PathBuf) -> Self {
        Self::find(error)
            .cloned()
            .unwrap_or_else(|| Self::Internal {
                detail: detail(error),
                logs,
            })
    }
    /// Adds `make()` to `error` unless the chain already names a typed cause.
    pub fn tag(error: anyhow::Error, make: impl FnOnce(&anyhow::Error) -> Self) -> anyhow::Error {
        if Self::find(&error).is_some() {
            return error;
        }
        let typed = make(&error);
        error.context(typed)
    }
    pub fn to_line(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_else(|_| {
            r#"{"code":"INTERNAL","detail":"Unprintable startup error","logs":""}"#.into()
        });
        format!("{}{json}", Self::LINE_PREFIX)
    }
    /// Parses and validates a line from `to_line`. None for any other line.
    pub fn from_line(line: &str) -> Option<Self> {
        if line.len() > MAX_LINE {
            return None;
        }
        let parsed: Self = serde_json::from_str(line.strip_prefix(Self::LINE_PREFIX)?).ok()?;
        parsed.valid().then_some(parsed)
    }
    fn valid(&self) -> bool {
        let text = |value: &str| value.len() <= MAX_TEXT && !value.contains('\0');
        let path = |value: &PathBuf| text(&value.to_string_lossy());
        let item = |value: &String| {
            text(value)
                && !value.is_empty()
                && !matches!(value.as_str(), "." | "..")
                && !value.contains(['/', '\\'])
        };
        match self {
            Self::DataDirUnexpectedItems { root, items } => {
                path(root)
                    && !items.is_empty()
                    && items.len() <= MAX_ITEMS
                    && items.iter().all(item)
            }
            Self::DataDirItemInvalid { root, item: name } => path(root) && item(name),
            Self::DataDirLinked { path: p }
            | Self::DataDirUnsupported { path: p, .. }
            | Self::DataDirUnsafeParent { path: p }
            | Self::DataDirChanged { path: p }
            | Self::HostAlreadyRunning { root: p }
            | Self::StorageNewer { path: p }
            | Self::CleanupPending { root: p } => path(p),
            Self::DataDirNotPrivate { path: p, detail }
            | Self::DataDirInaccessible { path: p, detail }
            | Self::InstallBroken { path: p, detail }
            | Self::StorageFailed { path: p, detail }
            | Self::EndpointFailed { path: p, detail }
            | Self::Internal { detail, logs: p } => path(p) && text(detail),
            Self::RemoteFailed { detail } => text(detail),
            Self::OtherVersionRunning => true,
        }
    }
}

/// An error chain as one bounded line of detail.
pub fn detail(error: &anyhow::Error) -> String {
    let mut text = format!("{error:#}").replace(['\r', '\n'], " ");
    if text.len() > 1000 {
        let mut end = 1000;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.message(), self.advice())
    }
}
impl std::error::Error for StartupError {}
