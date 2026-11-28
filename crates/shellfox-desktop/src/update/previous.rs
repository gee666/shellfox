//! apt keeps no copy of the package an update replaces, so a Linux update
//! fetches this version's .deb while it is still online. A rollback installs
//! it from `<update>/previous` without the network; the next ready start of
//! either version deletes it.
use super::{
    feed::Feed,
    journal::{self, Kept},
    platform::Platform,
};
use anyhow::Result;
use semver::Version;
use std::path::{Path, PathBuf};

pub(super) fn directory(desktop_dir: &Path) -> PathBuf {
    journal::directory(desktop_dir).join("previous")
}

/// The verified package of `current`, or None where a rollback needs none.
/// A release without a package for this machine is not kept, and a rollback
/// then downloads it. A failed download fails the update, which retries.
pub(super) async fn keep(
    feed: &Feed,
    platform: &Platform,
    current: &Version,
    desktop_dir: &Path,
) -> Result<Option<Kept>> {
    if !platform.restore_needs_package() {
        return Ok(None);
    }
    let asset = match feed.tagged(current, |v| platform.asset_name(v)).await {
        Ok(release) => release.asset,
        Err(error) => {
            eprintln!("Shellfox {current} release not found; a rollback downloads it: {error:#}");
            None
        }
    };
    let Some(asset) = asset else {
        return Ok(None);
    };
    let file = shellfox_service::update_download::slot(
        &directory(desktop_dir),
        &asset.name,
        &asset.sha256,
    )?;
    feed.download(&asset, &file, |_| {}).await?;
    Ok(Some(Kept {
        file,
        size: asset.size,
        sha256: asset.sha256,
    }))
}

/// The kept package, when it still has the bytes it was verified with.
pub(super) fn verified(kept: &Kept) -> bool {
    shellfox_service::update_download::verified(&kept.file, kept.size, &kept.sha256)
        .unwrap_or(false)
}
