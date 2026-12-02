//! A first start of an update that crashes, panics or is killed before its
//! host is ready reports nothing. So every launch of the unproven version
//! counts an attempt before the host or UI starts: a ready host clears the
//! journal, and a failure that explains itself resets the count. Once
//! `SILENT_FAILURES` launches ended unexplained, the next one rolls back.
use super::{
    after_update, current,
    journal::{self, Journal},
};
use anyhow::Result;
use std::path::Path;

const SILENT_FAILURES: u32 = 2;
const REASON: &str = "the new version closed unexpectedly";

/// Counts this launch. `stop_host` stops a host of this version that still
/// runs, and returns false when it must keep running; this launch then
/// starts as usual. Returns true when it rolled back instead, and the caller
/// exits.
pub(crate) fn begin(desktop_dir: &Path, stop_host: impl FnOnce() -> Result<bool>) -> bool {
    let notice = begin_with(desktop_dir, stop_host, |journal| {
        after_update::rollback(desktop_dir, journal, REASON, true)
    });
    notice
        .inspect(|text| crate::native_dialog::alert(text))
        .is_some()
}

fn begin_with(
    desktop_dir: &Path,
    stop_host: impl FnOnce() -> Result<bool>,
    restore: impl FnOnce(&Journal) -> Result<()>,
) -> Option<String> {
    let mut journal = journal::load(desktop_dir).filter(|j| j.unproven(&current()))?;
    if journal.attempts < SILENT_FAILURES {
        journal.attempts += 1;
        if let Err(error) = journal::save(desktop_dir, &journal) {
            eprintln!("Could not count the update's start attempt: {error:#}");
        }
        return None;
    }
    match stop_host() {
        Ok(true) => {}
        Ok(false) => return None,
        Err(error) => {
            eprintln!(
                "Could not stop Shellfox {} before going back: {error:#}",
                journal.to
            );
            return None;
        }
    }
    Some(after_update::notice(&journal, REASON, restore(&journal)))
}

/// The last start ended with an error it explained, not silently.
pub(crate) fn explained(desktop_dir: &Path) {
    if let Some(mut journal) =
        journal::load(desktop_dir).filter(|j| j.unproven(&current()) && j.attempts > 0)
    {
        journal.attempts = 0;
        let _ = journal::save(desktop_dir, &journal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::journal::Phase;

    fn installing(desktop: &Path) {
        journal::save(
            desktop,
            &Journal {
                from: semver::Version::new(0, 0, 1),
                to: current(),
                phase: Phase::Installing,
                reason: None,
                backup: None,
                package: None,
                attempts: 0,
            },
        )
        .unwrap();
    }
    fn never(_: &Journal) -> Result<()> {
        panic!("must not roll back")
    }

    #[test]
    fn the_third_launch_after_two_silent_failures_stops_the_host_and_rolls_back() {
        let desktop = tempfile::tempdir().unwrap();
        installing(desktop.path());
        for _ in 0..SILENT_FAILURES {
            assert_eq!(
                begin_with(desktop.path(), || panic!("no stop yet"), never),
                None
            );
        }
        let mut stopped = false;
        let mut restored = None;
        let notice = begin_with(
            desktop.path(),
            || {
                stopped = true;
                Ok(true)
            },
            |journal| {
                restored = Some(journal.from.clone());
                Ok(())
            },
        )
        .expect("rolled back");
        assert!(stopped);
        assert_eq!(restored, Some(semver::Version::new(0, 0, 1)));
        assert!(notice.contains("could not start: the new version closed unexpectedly"));
    }

    #[test]
    fn an_explained_failure_or_a_kept_host_does_not_roll_back() {
        let desktop = tempfile::tempdir().unwrap();
        installing(desktop.path());
        for _ in 0..SILENT_FAILURES {
            begin_with(desktop.path(), || Ok(true), never);
        }
        explained(desktop.path());
        assert_eq!(journal::load(desktop.path()).unwrap().attempts, 0);
        for _ in 0..SILENT_FAILURES {
            begin_with(desktop.path(), || Ok(true), never);
        }
        // The user keeps the running host: this launch starts as usual.
        assert_eq!(begin_with(desktop.path(), || Ok(false), never), None);
        assert_eq!(
            begin_with(desktop.path(), || anyhow::bail!("did not stop"), never),
            None
        );
    }

    #[test]
    fn launches_without_a_pending_update_count_nothing() {
        let desktop = tempfile::tempdir().unwrap();
        assert_eq!(begin_with(desktop.path(), || Ok(true), never), None);
        assert_eq!(journal::load(desktop.path()), None);
    }
}
