//! Signed-request admission: clock window, per-peer rate and replay state.
//! Any same-user device may send signed requests before approval, so every
//! budget here belongs to one peer and a flood only exhausts its own.
use super::{auth, invalid};
use crate::error;
use shellfox_protocol::{AppError, ErrorCode};
use std::collections::HashMap;

/// The helper signs with its clock; accept timestamps this far either way.
const SIGNED_WINDOW_MS: u64 = 30_000;
const RATE_WINDOW_MS: u64 = 1_000;
const RATE_PER_WINDOW: u16 = 240;
/// A peer at its full rate with on-time timestamps keeps about 7,200 live
/// signatures; future-dated ones can make it hit this and refuse itself.
const REPLAY_PER_PEER: usize = 8192;
/// Peers come from the tailnet peer map, which the helper caps at 1,000.
const TRACKED_PEERS: usize = 2000;

#[derive(Default)]
pub(super) struct Admission {
    last_clock: Option<u64>,
    peers: HashMap<String, PeerAdmission>,
}
struct PeerAdmission {
    window_start: u64,
    requests: u16,
    /// Signature → last instant its timestamp is inside the signed window.
    replay: HashMap<String, u64>,
    /// Earliest and latest expiry in `replay`, so sweeps only run when useful.
    replay_from: u64,
    replay_until: u64,
}
impl PeerAdmission {
    fn idle(&self, now: u64) -> bool {
        self.replay_until < now && now.saturating_sub(self.window_start) > RATE_WINDOW_MS
    }
}
impl Admission {
    pub(super) fn admit(
        &mut self,
        peer: &str,
        signature: &str,
        timestamp: u64,
        now: u64,
    ) -> Result<(), AppError> {
        if now.abs_diff(timestamp) > SIGNED_WINDOW_MS {
            return Err(auth());
        }
        // Never make an expired signed mutation reusable after a wall-clock
        // rollback. A new backend lifetime also rotates the helper secret.
        if self.last_clock.is_some_and(|previous| now < previous) {
            return Err(error(
                ErrorCode::AuthFailed,
                "Host clock moved backwards. Wait for clock correction before reconnecting.",
                false,
            ));
        }
        self.last_clock = Some(now);
        self.peers.retain(|_, state| !state.idle(now));
        if self.peers.len() >= TRACKED_PEERS && !self.peers.contains_key(peer) {
            return Err(invalid());
        }
        let state = self
            .peers
            .entry(peer.to_owned())
            .or_insert_with(|| PeerAdmission {
                window_start: now,
                requests: 0,
                replay: HashMap::new(),
                replay_from: u64::MAX,
                replay_until: 0,
            });
        if now.saturating_sub(state.window_start) > RATE_WINDOW_MS {
            state.window_start = now;
            state.requests = 0;
        }
        // Rate first: a refused request must not use replay capacity.
        state.requests = state.requests.saturating_add(1);
        if state.requests > RATE_PER_WINDOW {
            return Err(error(
                ErrorCode::Validation,
                "Remote request rate exceeded.",
                true,
            ));
        }
        if state.replay.contains_key(signature) {
            return Err(invalid());
        }
        if state.replay.len() >= REPLAY_PER_PEER {
            if state.replay_from >= now {
                return Err(invalid());
            }
            state.replay.retain(|_, until| *until >= now);
            state.replay_from = state.replay.values().copied().min().unwrap_or(u64::MAX);
        }
        // Past this instant the signed-window check refuses the signature anyway.
        let until = timestamp.saturating_add(SIGNED_WINDOW_MS);
        state.replay.insert(signature.to_owned(), until);
        state.replay_from = state.replay_from.min(until);
        state.replay_until = state.replay_until.max(until);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_700_000_000_000;
    fn signature(peer: &str, i: u64) -> String {
        format!("{peer}-{i:060}")
    }
    #[test]
    fn replays_are_refused_until_the_signature_leaves_the_window() {
        let mut admission = Admission::default();
        admission.admit("n-a", "sig", NOW, NOW).unwrap();
        for now in [NOW, NOW + 5_000, NOW + SIGNED_WINDOW_MS] {
            let error = admission.admit("n-a", "sig", NOW, now).unwrap_err();
            assert_eq!(error.code, ErrorCode::Validation);
        }
        let error = admission
            .admit("n-a", "sig", NOW, NOW + SIGNED_WINDOW_MS + 1)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AuthFailed);
    }
    #[test]
    fn rate_limited_requests_do_not_consume_replay_capacity() {
        let mut admission = Admission::default();
        for i in 0..u64::from(RATE_PER_WINDOW) {
            admission
                .admit("n-a", &signature("a", i), NOW, NOW)
                .unwrap();
        }
        let late = signature("a", 999);
        assert!(admission.admit("n-a", &late, NOW, NOW).is_err());
        assert_eq!(admission.peers["n-a"].replay.len(), 240);
        admission
            .admit("n-a", &late, NOW, NOW + RATE_WINDOW_MS + 1)
            .unwrap();
    }
    #[test]
    fn one_flooding_peer_cannot_block_another() {
        let mut admission = Admission::default();
        let mut sent = 0u64;
        let mut refused = false;
        // Future-dated at the full rate: each signature stays live for 60 s.
        for second in 0..40 {
            let now = NOW + second * (RATE_WINDOW_MS + 1);
            for _ in 0..RATE_PER_WINDOW {
                sent += 1;
                let result = admission.admit(
                    "n-flood",
                    &signature("f", sent),
                    now + SIGNED_WINDOW_MS,
                    now,
                );
                refused |= result.is_err();
            }
            admission
                .admit("n-approved", &signature("b", second), now, now)
                .unwrap();
        }
        assert!(refused, "the flooding peer must reach its own cap");
        assert!(
            sent > 8192,
            "the old global cap would have blocked everyone"
        );
        assert_eq!(admission.peers["n-flood"].replay.len(), REPLAY_PER_PEER);
    }
    #[test]
    fn idle_peers_are_forgotten_and_new_peers_are_bounded() {
        let mut admission = Admission::default();
        for i in 0..TRACKED_PEERS {
            admission.admit(&format!("n-{i}"), "sig", NOW, NOW).unwrap();
        }
        assert!(admission.admit("n-new", "sig", NOW, NOW).is_err());
        admission.admit("n-0", "other", NOW, NOW).unwrap();
        let later = NOW + SIGNED_WINDOW_MS + 1;
        admission.admit("n-new", "sig", later, later).unwrap();
        assert_eq!(admission.peers.len(), 1);
    }
}
