//! Normal, warn and critical per resource, with hysteresis and a disk
//! shrink-rate forecast.
use super::model::{Level, Reading};
use shellfox_core::Bands;
use std::collections::VecDeque;

/// How far back the disk forecast looks, and the least history it needs.
const FORECAST_WINDOW_MS: u64 = 5 * 60_000;
const FORECAST_MIN_SPAN_MS: u64 = 30_000;

#[derive(Debug)]
pub struct LevelState {
    pub level: Level,
    /// The next reading ignores the old level: its thresholds changed.
    afresh: bool,
    free: VecDeque<(u64, u64)>,
}
impl Default for LevelState {
    fn default() -> Self {
        Self {
            level: Level::Normal,
            afresh: false,
            free: VecDeque::new(),
        }
    }
}
impl LevelState {
    /// Leaves out the hysteresis once, after the thresholds changed.
    pub fn judge_afresh(&mut self) {
        self.afresh = true;
    }
    /// The level after `reading`. Critical below `critical`; warn below `warn`,
    /// under OS pressure or when the disk fills within `minutes_to_full`; back
    /// to normal only at `clear` or above.
    pub fn update(
        &mut self,
        reading: &Reading,
        bands: Bands,
        minutes_to_full: u32,
        now_ms: u64,
    ) -> Level {
        let filling = self
            .forecast(reading.free, now_ms)
            .is_some_and(|minutes| minutes_to_full > 0 && minutes < f64::from(minutes_to_full));
        let afresh = std::mem::take(&mut self.afresh);
        let was_low = self.level != Level::Normal && !afresh;
        self.level = if reading.free < bands.critical {
            Level::Critical
        } else if reading.free < bands.warn
            || reading.pressure
            || filling
            || (reading.free < bands.clear && was_low)
        {
            Level::Warn
        } else {
            Level::Normal
        };
        self.level
    }
    /// Minutes until `free` reaches zero at the rate it shrank over the window.
    fn forecast(&mut self, free: u64, now_ms: u64) -> Option<f64> {
        self.free.push_back((now_ms, free));
        while self
            .free
            .front()
            .is_some_and(|(at, _)| now_ms.saturating_sub(*at) > FORECAST_WINDOW_MS)
        {
            self.free.pop_front();
        }
        let (since, before) = *self.free.front()?;
        let span = now_ms.saturating_sub(since);
        let shrunk = before.checked_sub(free).filter(|bytes| *bytes > 0)?;
        (span >= FORECAST_MIN_SPAN_MS)
            .then(|| free as f64 / (shrunk as f64 / span as f64) / 60_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_guard::model::{Machine, Resource};

    const BANDS: Bands = Bands {
        critical: 10,
        warn: 30,
        clear: 50,
    };
    fn reading(free: u64) -> Reading {
        Reading {
            resource: Resource::Memory {
                machine: Machine::Host,
            },
            total: 100,
            free,
            pressure: false,
        }
    }
    #[test]
    fn hysteresis_needs_the_clear_threshold_to_return_to_normal() {
        let mut state = LevelState::default();
        let mut step = |free| state.update(&reading(free), BANDS, 0, 0);
        assert_eq!(step(40), Level::Normal);
        assert_eq!(step(29), Level::Warn);
        assert_eq!(step(45), Level::Warn, "between warn and clear stays warn");
        assert_eq!(step(9), Level::Critical);
        assert_eq!(step(20), Level::Warn, "critical relaxes to warn first");
        assert_eq!(step(45), Level::Warn);
        assert_eq!(step(50), Level::Normal);
        assert_eq!(step(45), Level::Normal, "normal stays normal above warn");
    }
    #[test]
    fn pressure_warns_early() {
        let mut state = LevelState::default();
        let mut pressured = reading(90);
        pressured.pressure = true;
        assert_eq!(state.update(&pressured, BANDS, 0, 0), Level::Warn);
    }
    #[test]
    fn a_fast_shrinking_disk_warns_before_its_threshold() {
        let gb = 1u64 << 30;
        let bands = Bands {
            critical: gb,
            warn: 2 * gb,
            clear: 3 * gb,
        };
        let disk = |free| Reading {
            resource: Resource::Disk {
                machine: Machine::Host,
                path: "/".into(),
            },
            total: 100 * gb,
            free,
            pressure: false,
        };
        let mut state = LevelState::default();
        // 1 GB a minute with 40 GB left: 40 minutes to full.
        assert_eq!(state.update(&disk(41 * gb), bands, 30, 0), Level::Normal);
        assert_eq!(
            state.update(&disk(40 * gb), bands, 30, 60_000),
            Level::Normal
        );
        assert_eq!(
            state.update(&disk(40 * gb), bands, 30, 60_000),
            Level::Normal
        );
        // 20 GB in a minute: two minutes left.
        let mut state = LevelState::default();
        state.update(&disk(41 * gb), bands, 30, 0);
        assert_eq!(state.update(&disk(21 * gb), bands, 30, 60_000), Level::Warn);
        // The forecast is off at 0 minutes.
        let mut state = LevelState::default();
        state.update(&disk(41 * gb), bands, 0, 0);
        assert_eq!(
            state.update(&disk(21 * gb), bands, 0, 60_000),
            Level::Normal
        );
    }
}
