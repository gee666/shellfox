//! Messages on their way into agent terminals. A message waits while the user
//! has a half-typed draft in that tab, is dropped once no agent works there, and
//! is typed only after a check that started after the user's last keystroke
//! still found the agent, so it never lands in a shell. Text and Enter are two
//! writes, so no program takes the pair for a paste.
use super::policy::{Notice, NoticeKind};
use super::status::HeldNotice;
use shellfox_core::TabId;
use std::collections::HashMap;

/// Typing waits this long after the user's last keystroke.
const AFTER_KEYS_MS: u64 = 500;
/// Enter follows the text after this long.
const ENTER_AFTER_MS: u64 = 200;

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Type(TabId, String),
    Enter(TabId),
}
/// What the owner knows about a tab now.
#[derive(Clone, Copy, Debug)]
pub struct TabState {
    /// The latest check found an agent there and its terminal is working now.
    pub working: bool,
    /// Whether the user's last keystrokes left a draft, and when they were typed.
    pub draft: Option<(bool, u64)>,
}

#[derive(Default)]
struct Queue {
    notices: Vec<Notice>,
    enter_at: Option<u64>,
}
#[derive(Default)]
pub struct Outbox {
    tabs: HashMap<TabId, Queue>,
}
impl Outbox {
    /// Queues messages. An all-clear cancels a warning still waiting for the
    /// same resource, and is itself dropped when the agent never got one.
    pub fn push(&mut self, notices: Vec<Notice>) {
        for notice in notices {
            let queue = self.tabs.entry(notice.tab).or_default();
            if notice.kind == NoticeKind::Clear {
                let before = queue.notices.len();
                queue
                    .notices
                    .retain(|n| !(n.kind == NoticeKind::Warn && n.resource == notice.resource));
                let killed = queue
                    .notices
                    .iter()
                    .any(|n| n.kind == NoticeKind::Killed && n.resource == notice.resource);
                if queue.notices.len() < before && !killed {
                    continue;
                }
            }
            // A newer warning for the same resource replaces an older one.
            if notice.kind == NoticeKind::Warn {
                queue
                    .notices
                    .retain(|n| !(n.kind == NoticeKind::Warn && n.resource == notice.resource));
            }
            queue.notices.push(notice);
        }
    }
    pub fn clear(&mut self) {
        self.tabs.clear();
    }
    /// What to write now. `checked_ms` is when the latest check started.
    pub fn due(
        &mut self,
        now_ms: u64,
        hold: bool,
        checked_ms: u64,
        state: impl Fn(TabId) -> TabState,
        line: impl Fn(&[String]) -> String,
    ) -> Vec<Step> {
        let mut steps = Vec::new();
        for (tab, queue) in &mut self.tabs {
            if let Some(at) = queue.enter_at {
                if now_ms >= at {
                    queue.enter_at = None;
                    steps.push(Step::Enter(*tab));
                }
                continue;
            }
            if queue.notices.is_empty() {
                continue;
            }
            let state = state(*tab);
            if !state.working {
                queue.notices.clear();
                continue;
            }
            match state.draft {
                Some((true, _)) if hold => continue,
                Some((_, at)) if now_ms < at.saturating_add(AFTER_KEYS_MS) || checked_ms <= at => {
                    continue
                }
                _ => {}
            }
            let bodies: Vec<String> = queue.notices.drain(..).map(|n| n.body).collect();
            steps.push(Step::Type(*tab, line(&bodies)));
            queue.enter_at = Some(now_ms.saturating_add(ENTER_AFTER_MS));
        }
        self.tabs
            .retain(|_, queue| !queue.notices.is_empty() || queue.enter_at.is_some());
        steps
    }
    /// A tab's Enter failed or the tab is gone: forget it.
    pub fn forget(&mut self, tab: TabId) {
        self.tabs.remove(&tab);
    }
    /// Messages waiting on a draft, for the UI.
    pub fn held(&self, line: impl Fn(&[String]) -> String) -> Vec<HeldNotice> {
        self.tabs
            .iter()
            .filter(|(_, queue)| !queue.notices.is_empty())
            .map(|(tab, queue)| HeldNotice {
                tab_id: *tab,
                text: line(
                    &queue
                        .notices
                        .iter()
                        .map(|n| n.body.clone())
                        .collect::<Vec<_>>(),
                ),
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
