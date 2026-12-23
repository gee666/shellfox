//! The background check-and-download loop behind the sidebar notice. It keeps
//! checking after a download, so a release published meanwhile replaces the
//! staged one and a restart always installs the latest version.
use super::{
    Notice, Problem, Worker,
    feed::{self, Feed, Release},
    journal,
    platform::{Platform, Prepared},
};
use anyhow::Result;
use semver::Version;
use shellfox_service::update_download::{self, Failure};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CHECK_INTERVAL: Duration = Duration::from_secs(3600);
/// A lost connection retries sooner than the hourly check.
const OFFLINE_RETRY: Duration = Duration::from_secs(300);

pub(super) async fn run(worker: Arc<Worker>, current: Version, desktop_dir: PathBuf) {
    let Ok(feed) = Feed::new() else {
        return;
    };
    let Ok(platform) = tokio::task::spawn_blocking(Platform::detect).await else {
        return;
    };
    // The version this one replaced after it failed to start, and why.
    let mut skipped = journal::load(&desktop_dir).filter(|journal| journal.restored(&current));
    let mut release = None;
    let mut attempted = None;
    let mut failure = None;
    let mut staged: Option<Version> = None;
    let mut next_check = Instant::now();
    loop {
        let manual = worker.with(|s| std::mem::take(&mut s.manual_download));
        let verify = worker.with(|s| s.install_requested);
        if manual && skipped.take().is_some() {
            journal::clear(&desktop_dir);
        }
        let automatic = worker.with(|s| s.preference == Some(true));
        let wanted = |r: &Release| {
            attempted.as_ref() != Some(&r.version)
                && skipped.as_ref().is_none_or(|s| s.to != r.version)
        };
        let auto_requested = automatic && can_download(&release, &platform, &current, wanted);
        let periodic = Instant::now() >= next_check;
        if manual || auto_requested || periodic || verify {
            next_check = Instant::now() + CHECK_INTERVAL;
            match feed.check(|version| platform.asset_name(version)).await {
                Ok(fresh) => {
                    if release
                        .as_ref()
                        .is_none_or(|old: &Release| old.version != fresh.version)
                    {
                        failure = skipped.as_ref().filter(|s| s.to == fresh.version).map(|s| {
                            Problem::RolledBack {
                                reason: s.reason.clone().unwrap_or_default(),
                            }
                        });
                    }
                    release = Some(fresh);
                    if staged.is_none() {
                        publish(&worker, &release, &platform, &current, failure.clone());
                    }
                    let automatic = worker.with(|s| s.preference == Some(true));
                    let closing = worker.with(|s| s.manual_close || s.final_close.is_some());
                    let download = can_download(&release, &platform, &current, |r| {
                        requested(r, staged.as_ref(), manual, automatic, closing, wanted(r))
                    });
                    if download
                        && let Some((r, asset)) = release
                            .as_ref()
                            .and_then(|r| r.asset.as_ref().map(|a| (r, a)))
                    {
                        attempted = Some(r.version.clone());
                        // The new download replaces the older staged file.
                        staged = None;
                        worker.publish(
                            Some(Notice::Downloading {
                                version: r.version.clone(),
                                received: 0,
                                total: asset.size,
                            }),
                            |s| s.prepared = None,
                        );
                        match stage(&feed, &platform, r, asset, &worker, &desktop_dir, &current)
                            .await
                        {
                            Ok(prepared) => {
                                staged = Some(r.version.clone());
                                worker.publish(Some(Notice::Ready), |s| {
                                    s.prepared = Some(prepared);
                                });
                            }
                            Err(error) => {
                                eprintln!(
                                    "Shellfox update could not be downloaded or verified: {error:#}"
                                );
                                let kind = Failure::of(&error);
                                if kind == Failure::Offline {
                                    // The partial file stays; the retry continues it.
                                    attempted = None;
                                    next_check = Instant::now() + OFFLINE_RETRY;
                                }
                                failure = Some(Problem::Download(kind));
                                publish(&worker, &release, &platform, &current, failure.clone());
                            }
                        }
                    }
                }
                Err(_) if manual || auto_requested => {
                    if auto_requested {
                        attempted = release.as_ref().map(|r| r.version.clone());
                    }
                    if manual {
                        failure = Some(Problem::ReleaseCheck);
                        publish(&worker, &release, &platform, &current, failure.clone());
                    }
                }
                Err(_) => {}
            }
        }
        if verify {
            // Offline or failed checks install what is staged; a failed
            // download of a newer release already shows its error instead.
            let ready = staged.is_some();
            let notice = worker.with(|s| s.phase.clone());
            worker.publish(if ready { Some(Notice::Ready) } else { notice }, |s| {
                s.install_requested = false;
                s.install_ready = ready;
            });
        }
        tokio::select! {
            () = worker.wake.notified() => {},
            () = tokio::time::sleep_until(next_check.into()) => {},
        }
    }
}

/// Whether to download `release` now. A staged update is replaced by a newer
/// release without asking again, since the user already chose to update, but
/// never while a close is about to install it.
fn requested(
    release: &Release,
    staged: Option<&Version>,
    manual: bool,
    automatic: bool,
    closing: bool,
    wanted: bool,
) -> bool {
    match staged {
        Some(staged) => !closing && wanted && release.version > *staged,
        None => manual || (automatic && wanted),
    }
}

fn can_download(
    release: &Option<Release>,
    platform: &Platform,
    current: &Version,
    requested: impl FnOnce(&Release) -> bool,
) -> bool {
    platform.reason().is_none()
        && release
            .as_ref()
            .is_some_and(|r| r.version > *current && r.asset.is_some() && requested(r))
}

fn publish(
    worker: &Worker,
    release: &Option<Release>,
    platform: &Platform,
    current: &Version,
    error: Option<Problem>,
) {
    let notice = release
        .as_ref()
        .filter(|r| r.version > *current)
        .map(|r| Notice::Available {
            version: r.version.clone(),
            reason: platform.reason().or_else(|| {
                r.asset
                    .is_none()
                    .then_some("This release has no verified installer for this platform. Download it from the releases page.")
            }),
            error,
        });
    worker.publish(notice, |_| {});
}

/// Downloads, or continues downloading, into the update directory, then
/// verifies the package for this platform. `current`'s own package is kept
/// where a rollback needs one.
async fn stage(
    feed: &Feed,
    platform: &Platform,
    release: &Release,
    asset: &feed::Asset,
    worker: &Worker,
    desktop_dir: &Path,
    current: &Version,
) -> Result<Prepared> {
    let file = download(feed, asset, desktop_dir, |received| {
        worker.publish(
            Some(Notice::Downloading {
                version: release.version.clone(),
                received,
                total: asset.size,
            }),
            |_| {},
        );
    })
    .await?;
    let previous = super::previous::keep(feed, platform, current, desktop_dir).await?;
    let work = tempfile::Builder::new()
        .prefix("shellfox-update-")
        .tempdir()?;
    let (platform, version, asset) = (platform.clone(), release.version.clone(), asset.clone());
    let prepared = tokio::task::spawn_blocking(move || {
        platform.prepare(file, &version, work, asset.size, &asset.sha256)
    })
    .await??;
    Ok(prepared.with_previous(previous))
}

/// The release file under `<desktop dir>/update/downloads`. Other downloads
/// are removed.
pub(super) async fn download(
    feed: &Feed,
    asset: &feed::Asset,
    desktop_dir: &Path,
    report: impl Fn(u64),
) -> Result<PathBuf> {
    let file = update_download::slot(&downloads(desktop_dir), &asset.name, &asset.sha256)?;
    feed.download(asset, &file, report).await?;
    Ok(file)
}

pub(super) fn downloads(desktop_dir: &Path) -> PathBuf {
    journal::directory(desktop_dir).join("downloads")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_release_replaces_the_staged_update_unless_a_close_installs_it() {
        let release = |version: &str| Release {
            version: version.parse().unwrap(),
            asset: None,
        };
        let staged: Version = "1.1.0".parse().unwrap();
        let newer = release("1.2.0");
        // Already staged: no preference or click is needed for a newer release.
        assert!(requested(&newer, Some(&staged), false, false, false, true));
        assert!(!requested(&newer, Some(&staged), false, false, true, true));
        assert!(!requested(&newer, Some(&staged), false, true, false, false));
        assert!(!requested(
            &release("1.1.0"),
            Some(&staged),
            true,
            true,
            false,
            true
        ));
        // Nothing staged: only a click or the automatic preference downloads.
        assert!(!requested(&newer, None, false, false, false, true));
        assert!(requested(&newer, None, true, false, false, false));
        assert!(requested(&newer, None, false, true, false, true));
    }
}
