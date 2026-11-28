//! Host root inspection failures as the startup errors the user reads.
use super::*;

/// `safe`, as the startup error the user reads for the data root path.
pub(super) fn safe_at(info: &Metadata, path: &Path) -> Result<()> {
    let linked = info.file_type().is_symlink();
    #[cfg(windows)]
    let linked = linked || {
        use cap_std::fs::MetadataExt;
        info.file_attributes() & 0x400 != 0
    };
    if linked {
        return Err(StartupError::DataDirLinked { path: path.into() }.into());
    }
    if !info.is_dir() {
        return Err(unsupported(path, UnsupportedReason::NotAFolder));
    }
    safe(info)
}
pub(super) fn unsupported(path: &Path, reason: UnsupportedReason) -> anyhow::Error {
    StartupError::DataDirUnsupported {
        path: path.into(),
        reason,
    }
    .into()
}
pub(super) fn inaccessible(path: &Path) -> impl FnOnce(std::io::Error) -> anyhow::Error + '_ {
    move |error| {
        StartupError::DataDirInaccessible {
            path: path.into(),
            detail: error.to_string(),
        }
        .into()
    }
}
