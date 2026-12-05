use crate::{owner::Step, Service};
use anyhow::Result;

impl Service {
    pub(crate) fn pump_activity(&mut self) {
        self.owner_health.step(Step::ActivityLive);
        self.activity_collect_live();
        let Ok(now) = self.activity.now_ms() else {
            self.activity.publisher.invalidate();
            return;
        };
        if !self.activity.owner.tick(now).is_empty() {
            self.activity.dirty = true;
        }
        if self.ownership_lost.is_cancelled() {
            self.activity.publisher.invalidate();
            return;
        }
        let _ = self.flush_collected_activity(false);
        // A started, exited or added tab is published at once; the rest polls.
        // Missing facts (a failed capture) keep waiting for the poll.
        self.owner_health.step(Step::ActivitySnapshot);
        let stale = crate::activity::integration::read_source(&self.activity.watch)
            .is_some_and(|source| !crate::facts::capture::lifecycle_current(self, &source));
        if now < self.activity.next_poll_ms && !stale {
            return;
        }
        self.activity.next_poll_ms = now.saturating_add(500);
        let capture = (|| -> Result<()> {
            let settings = self.host.global_settings()?;
            if self.activity.rules != settings.process_rules {
                self.activity.owner.rules_changed();
                self.activity.rules = settings.process_rules.clone();
                self.activity.dirty = true;
            }
            self.activity.apply_visibility()?;
            self.owner_health.step(Step::ActivityProcesses);
            let updates = self.activity.owner.poll_processes(
                &self.terminals,
                &self.activity.rules,
                now,
                4,
                false,
            );
            self.activity.dirty |= !updates.is_empty();
            for update in updates {
                let home = self.activity.owner.home(update.identity);
                if let Some(home) = home.filter(|_| update.touch_session) {
                    let _ = self.activity.persistence.touch(home, now);
                }
            }
            self.owner_health.step(Step::ActivitySnapshot);
            let current_revision = crate::activity::integration::read_source(&self.activity.watch)
                .map(|source| source.snapshot.revision);
            if stale || self.activity.dirty || current_revision != Some(self.host.revision()) {
                self.publish_source_facts(self.host.snapshot()?, settings)?;
            }
            Ok(())
        })();
        if capture.is_err() {
            self.activity.publisher.invalidate();
        }
    }
}
