//! Peer catalog reads after connect: again only when the host reports a change,
//! and no sooner than the pacing below allows.
use super::*;
use crate::host_client::peer_v1::StaleCatalog;
use std::time::{Duration, Instant};

impl Root {
    pub(crate) fn poll_peer_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.peer_ui.frozen || self.close.closing {
            return;
        }
        let now = Instant::now();
        let retries: Vec<_> = self
            .peers
            .peers
            .iter()
            .filter_map(|(id, state)| {
                let due = self
                    .peer_ui
                    .metadata_polls
                    .get(id)
                    .is_some_and(|deadline| deadline.is_some_and(|time| time <= now));
                (state.remembered
                    && state.online
                    && state.owner_connected
                    && state.phase == source::Phase::Reconnecting
                    && !state.pending
                    && due)
                    .then(|| id.clone())
            })
            .collect();
        for id in retries {
            self.peer_ui
                .metadata_polls
                .insert(id.clone(), Some(now + Duration::from_secs(2)));
            self.notify_at(now + Duration::from_secs(2), cx);
            self.connect_catalog(id, window, cx);
        }
        // A stream outlives its connection only while a live view still needs it to recover.
        let idle: Vec<_> = self
            .peer_ui
            .v1_streams
            .keys()
            .filter(|peer| {
                self.peers
                    .peers
                    .get(*peer)
                    .is_none_or(|state| state.phase != source::Phase::Connected)
                    && !self
                        .peer_ui
                        .v1_views
                        .iter()
                        .any(|((id, _), view)| id == *peer && !view.read(cx).peer_released())
            })
            .cloned()
            .collect();
        for peer in idle {
            self.peer_ui.v1_streams.remove(&peer);
        }
        let peers: Vec<_> = self
            .peers
            .peers
            .iter()
            .filter_map(|(peer, state)| {
                if state.phase != source::Phase::Connected
                    || self.peer_ui.pending.contains(peer)
                    || state.pending
                    || matches!(self.peer_ui.metadata_polls.get(peer), Some(None))
                {
                    return None;
                }
                let cycle = source::PeerCycle {
                    peer: peer.clone(),
                    generation: state.cycle,
                };
                let api = self.peer_api(&cycle).ok()?;
                let catalog = api.binding().state().catalog;
                Some((cycle, api, catalog))
            })
            .collect();
        for (cycle, api, catalog) in peers {
            // The stream's polls bump the catalog on every host change.
            self.start_v1_stream(cycle.peer.clone(), api.binding().clone(), window, cx);
            let read = self.peer_ui.catalog_reads.get_mut(&cycle.peer);
            match CatalogRead::due(read, cycle.generation, catalog, now) {
                CatalogDue::Skip => continue,
                CatalogDue::WakeAt(at) => {
                    self.notify_at(at, cx);
                    continue;
                }
                CatalogDue::Read => {}
            }
            self.peer_ui.metadata_polls.insert(cycle.peer.clone(), None);
            cx.spawn_in(window, async move |root, cx| {
                let started = Instant::now();
                let result = api.catalog().await;
                let _ = root.update_in(cx, |root, _, cx| {
                    root.peer_ui.metadata_polls.remove(&cycle.peer);
                    if !root.peers.current(&cycle) {
                        return;
                    }
                    if root.peer_ui.frozen || root.close.closing {
                        return;
                    }
                    match result {
                        Ok(peer_catalog) => {
                            root.peer_ui.catalog_reads.insert(
                                cycle.peer.clone(),
                                CatalogRead::new(cycle.generation, catalog, started),
                            );
                            if root.peers.catalog(&cycle, peer_catalog) {
                                root.reconcile_peer_file_catalog(&cycle.peer, cx);
                            }
                        }
                        // A stale read keeps the connection; the host's next
                        // reported change reads again, never a timer.
                        Err(error) if error.downcast_ref::<StaleCatalog>().is_some() => {
                            root.peer_ui.catalog_reads.insert(
                                cycle.peer.clone(),
                                CatalogRead::new(cycle.generation, catalog, started),
                            );
                            root.notify_machine_error(&error.to_string(), cx);
                        }
                        Err(error) => {
                            root.notify_machine_error(&error.to_string(), cx);
                            root.peers.phase(
                                &cycle,
                                source::Phase::Reconnecting,
                                Some(connection_view::CONNECTION_FAILURE.into()),
                            );
                            root.retry_peer_read(&cycle, cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

impl Root {
    /// Reconnecting retries a failed peer read on its own schedule.
    pub(super) fn retry_peer_read(&mut self, cycle: &source::PeerCycle, cx: &mut Context<Self>) {
        let retry = Instant::now() + Duration::from_secs(1);
        self.peer_ui
            .metadata_polls
            .insert(cycle.peer.clone(), Some(retry));
        self.notify_at(retry, cx);
        cx.notify();
    }
}

/// Shortest gap between the end of one catalog read and the start of the next.
const MIN_CATALOG_GAP: Duration = Duration::from_millis(500);
/// Longest gap a slow read can earn, so a busy host still refreshes.
const MAX_CATALOG_GAP: Duration = Duration::from_secs(10);

/// The catalog revision a connected peer's last read saw, and when the next may start.
pub(super) struct CatalogRead {
    generation: u64,
    catalog: u64,
    next: Instant,
    wake_set: bool,
}

pub(super) enum CatalogDue {
    Skip,
    WakeAt(Instant),
    Read,
}

impl CatalogRead {
    pub(super) fn new(generation: u64, catalog: u64, started: Instant) -> Self {
        Self::finished(generation, catalog, started, Instant::now())
    }

    /// A host can report a change after every read. Waiting at least as long as
    /// the read took keeps such a host to half the viewer's time at most.
    fn finished(generation: u64, catalog: u64, started: Instant, finished: Instant) -> Self {
        let gap = finished
            .saturating_duration_since(started)
            .clamp(MIN_CATALOG_GAP, MAX_CATALOG_GAP);
        Self {
            generation,
            catalog,
            next: finished + gap,
            wake_set: false,
        }
    }

    /// A connected peer is read once per connection, then again after a reported
    /// change once its gap has passed. A pending gap asks for one wake-up only.
    fn due(read: Option<&mut Self>, generation: u64, catalog: u64, now: Instant) -> CatalogDue {
        match read {
            Some(read) if read.generation == generation => {
                if read.catalog == catalog {
                    CatalogDue::Skip
                } else if now >= read.next {
                    CatalogDue::Read
                } else if std::mem::replace(&mut read.wake_set, true) {
                    CatalogDue::Skip
                } else {
                    CatalogDue::WakeAt(read.next)
                }
            }
            _ => CatalogDue::Read,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_at(start: Instant, took: Duration) -> CatalogRead {
        CatalogRead::finished(3, 0, start, start + took)
    }

    #[test]
    fn an_idle_connected_peer_is_read_once() {
        let start = Instant::now();
        let later = start + MAX_CATALOG_GAP * 2;
        assert!(matches!(
            CatalogRead::due(None, 3, 0, start),
            CatalogDue::Read
        ));
        let mut read = read_at(start, Duration::ZERO);
        assert!(matches!(
            CatalogRead::due(Some(&mut read), 3, 0, later),
            CatalogDue::Skip
        ));
        assert!(matches!(
            CatalogRead::due(Some(&mut read), 3, 1, later),
            CatalogDue::Read
        ));
        assert!(matches!(
            CatalogRead::due(Some(&mut read), 4, 0, start),
            CatalogDue::Read
        ));
    }

    #[test]
    fn a_change_right_after_a_read_waits_for_one_wake_up() {
        let start = Instant::now();
        let mut read = read_at(start, Duration::from_millis(10));
        let next = start + Duration::from_millis(10) + MIN_CATALOG_GAP;
        let early = start + Duration::from_millis(20);
        assert!(
            matches!(CatalogRead::due(Some(&mut read), 3, 1, early), CatalogDue::WakeAt(at) if at == next)
        );
        assert!(matches!(
            CatalogRead::due(Some(&mut read), 3, 1, early),
            CatalogDue::Skip
        ));
        assert!(matches!(
            CatalogRead::due(Some(&mut read), 3, 1, next),
            CatalogDue::Read
        ));
    }

    #[test]
    fn a_slow_read_earns_a_longer_gap_up_to_the_cap() {
        let start = Instant::now();
        let slow = read_at(start, Duration::from_secs(3));
        assert_eq!(slow.next, start + Duration::from_secs(6));
        let stuck = read_at(start, Duration::from_secs(60));
        assert_eq!(
            stuck.next,
            start + Duration::from_secs(60) + MAX_CATALOG_GAP
        );
    }
}
