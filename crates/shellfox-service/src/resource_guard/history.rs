//! Recent memory and write counters per process or container, for growth and
//! write-rate scoring.
use super::model::{Process, VictimKey};
use std::collections::{HashMap, VecDeque};

struct Sample {
    at_ms: u64,
    memory: u64,
    written: Option<u64>,
}

#[derive(Default)]
pub struct History {
    samples: HashMap<VictimKey, VecDeque<Sample>>,
}
impl History {
    /// Adds this check's values and forgets what is older than `window_ms` or gone.
    pub fn record(&mut self, processes: &[Process], now_ms: u64, window_ms: u64) {
        let mut next = HashMap::with_capacity(processes.len());
        for process in processes {
            let mut samples = self.samples.remove(&process.key).unwrap_or_default();
            samples.push_back(Sample {
                at_ms: now_ms,
                memory: process.memory,
                written: process.written,
            });
            while samples
                .front()
                .is_some_and(|sample| now_ms.saturating_sub(sample.at_ms) > window_ms)
            {
                samples.pop_front();
            }
            next.insert(process.key.clone(), samples);
        }
        self.samples = next;
    }
    /// Bytes gained since its lowest point in the window.
    pub fn growth(&self, key: &VictimKey) -> u64 {
        self.samples.get(key).map_or(0, |samples| {
            let low = samples.iter().map(|s| s.memory).min().unwrap_or(0);
            samples
                .back()
                .map_or(0, |last| last.memory.saturating_sub(low))
        })
    }
    /// Bytes written per second over the window.
    pub fn write_rate(&self, key: &VictimKey) -> u64 {
        let Some(samples) = self.samples.get(key) else {
            return 0;
        };
        let written: Vec<_> = samples
            .iter()
            .filter_map(|s| s.written.map(|w| (s.at_ms, w)))
            .collect();
        match (written.first(), written.last()) {
            (Some((since, first)), Some((at, last))) if at > since => {
                last.saturating_sub(*first).saturating_mul(1000) / (at - since)
            }
            _ => 0,
        }
    }
}
