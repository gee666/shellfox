//! What the notice stack shows, for how long, and what merges.
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
mod conditions;

pub(super) const INFO_LIFETIME: Duration = Duration::from_secs(2);
pub(super) const ERROR_LIFETIME: Duration = Duration::from_secs(6);
pub(super) const ACCESS_LIFETIME: Duration = Duration::from_secs(12);
/// A new timed notice beyond this pushes out the oldest timed one. Sticky
/// notices are never pushed out: they are the ones the user must not miss.
const TIMED_LIMIT: usize = 4;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Level {
    Info,
    Error,
    /// Stays until closed by hand or until its condition resolves.
    Sticky,
}

/// What a sticky notice stands for. One notice per condition.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Condition {
    Startup,
    Accessibility,
    HostStall,
    Update,
    Settings,
    FileSave,
    Peer(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    ReviewAccess,
    AskRestartHost,
    RestartHost,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Identity {
    Condition(Condition),
    Message {
        level: Level,
        key: Option<String>,
        code: Option<String>,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Timer {
    Sticky,
    Running(Instant),
    Paused(Duration),
}

pub(crate) struct Notice {
    pub(crate) id: u64,
    pub(crate) level: Level,
    pub(crate) message: String,
    pub(crate) details: Option<String>,
    pub(crate) action: Option<Action>,
    /// How many identical notices this one stands for.
    pub(crate) count: u32,
    identity: Identity,
    lifetime: Duration,
    timer: Timer,
}
impl Notice {
    /// The whole notice, details included, as the copy button writes it.
    pub(crate) fn text(&self) -> String {
        match &self.details {
            Some(details) => format!("{}\n\n{details}", self.message),
            None => self.message.clone(),
        }
    }
    fn timer_from(&self, now: Instant) -> Timer {
        match self.timer {
            Timer::Sticky => Timer::Sticky,
            Timer::Running(_) => Timer::Running(now + self.lifetime),
            Timer::Paused(_) => Timer::Paused(self.lifetime),
        }
    }
}

pub(super) struct Spec {
    identity: Identity,
    level: Level,
    message: String,
    details: Option<String>,
    action: Option<Action>,
    lifetime: Duration,
}
impl Spec {
    pub(super) fn message(
        level: Level,
        key: Option<String>,
        code: Option<String>,
        message: String,
    ) -> Self {
        Self {
            identity: Identity::Message {
                level,
                key,
                code,
                message: message.clone(),
            },
            level,
            message,
            details: None,
            action: None,
            lifetime: match level {
                Level::Info => INFO_LIFETIME,
                Level::Error | Level::Sticky => ERROR_LIFETIME,
            },
        }
    }
    pub(super) fn condition(condition: Condition, message: String) -> Self {
        Self {
            identity: Identity::Condition(condition),
            ..Self::message(Level::Sticky, None, None, message)
        }
    }
    pub(super) fn details(mut self, details: Option<String>) -> Self {
        self.details = details;
        self
    }
    pub(super) fn action(mut self, action: Option<Action>) -> Self {
        self.action = action;
        self
    }
    pub(super) fn lifetime(mut self, lifetime: Duration) -> Self {
        self.lifetime = lifetime;
        self
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Pushed {
    New(u64),
    Merged(u64),
    Suppressed,
}

#[derive(Default)]
pub(crate) struct Notifications {
    notices: Vec<Notice>,
    serial: u64,
    /// Timed notices closed by hand stay closed until they would have expired.
    closed: HashMap<Identity, Instant>,
    /// Held conditions whose notice was closed by hand; cleared on release.
    waived: HashSet<Condition>,
    pub(super) pending_access: HashSet<String>,
    /// When the scheduled expiry check runs.
    pub(super) wake: Option<Instant>,
    /// The stack's mouse selection, copied with Ctrl/Cmd+C.
    pub(super) selection: crate::chrome::text_selection::Selection,
}

impl Notifications {
    pub(crate) fn info(&mut self, message: String) {
        self.push(
            Spec::message(Level::Info, None, None, message),
            Instant::now(),
        );
    }

    /// A transient error.
    pub(crate) fn error(&mut self, message: String) {
        self.push(
            Spec::message(Level::Error, None, None, message),
            Instant::now(),
        );
    }

    /// A sticky notice for an event, such as a failed transfer.
    pub(crate) fn sticky(&mut self, message: String) {
        self.push(
            Spec::message(Level::Sticky, None, None, message),
            Instant::now(),
        );
    }

    pub(super) fn push(&mut self, spec: Spec, now: Instant) -> Pushed {
        self.closed.retain(|_, until| *until > now);
        if let Some(notice) = self
            .notices
            .iter_mut()
            .find(|notice| notice.identity == spec.identity)
        {
            if notice.message == spec.message {
                notice.count += 1;
            } else {
                notice.message = spec.message;
                notice.count = 1;
            }
            notice.details = spec.details;
            notice.action = spec.action;
            notice.lifetime = spec.lifetime;
            notice.timer = notice.timer_from(now);
            return Pushed::Merged(notice.id);
        }
        if self.closed.contains_key(&spec.identity) {
            return Pushed::Suppressed;
        }
        let timer = if spec.level == Level::Sticky {
            Timer::Sticky
        } else {
            let timed = self.notices.iter().filter(|n| n.timer != Timer::Sticky);
            if timed.count() == TIMED_LIMIT
                && let Some(oldest) = self.notices.iter().position(|n| n.timer != Timer::Sticky)
            {
                self.notices.remove(oldest);
            }
            Timer::Running(now + spec.lifetime)
        };
        self.serial += 1;
        self.notices.push(Notice {
            id: self.serial,
            level: spec.level,
            message: spec.message,
            details: spec.details,
            action: spec.action,
            count: 1,
            identity: spec.identity,
            lifetime: spec.lifetime,
            timer,
        });
        Pushed::New(self.serial)
    }

    pub(super) fn notices(&self) -> &[Notice] {
        &self.notices
    }

    pub(super) fn notice(&self, id: u64) -> Option<&Notice> {
        self.notices.iter().find(|notice| notice.id == id)
    }

    /// Replaces a notice's text and action, as when it asks for confirmation.
    pub(super) fn revise(&mut self, id: u64, message: &str, action: Option<Action>) -> bool {
        let Some(notice) = self.notices.iter_mut().find(|notice| notice.id == id) else {
            return false;
        };
        message.clone_into(&mut notice.message);
        notice.action = action;
        true
    }

    /// The pointer entered or left a notice: its countdown pauses or resumes.
    pub(super) fn hover(&mut self, id: u64, inside: bool, now: Instant) -> bool {
        let Some(notice) = self.notices.iter_mut().find(|notice| notice.id == id) else {
            return false;
        };
        let timer = match (notice.timer, inside) {
            (Timer::Running(at), true) => Timer::Paused(at.saturating_duration_since(now)),
            (Timer::Paused(left), false) => Timer::Running(now + left),
            (timer, _) => timer,
        };
        std::mem::replace(&mut notice.timer, timer) != timer
    }

    /// Closed by hand.
    pub(super) fn close(&mut self, id: u64, now: Instant) -> bool {
        let Some(index) = self.notices.iter().position(|notice| notice.id == id) else {
            return false;
        };
        let notice = self.notices.remove(index);
        match (notice.timer, notice.identity) {
            (Timer::Running(until), identity) => {
                self.closed.insert(identity, until);
            }
            (Timer::Paused(left), identity) => {
                self.closed.insert(identity, now + left);
            }
            (Timer::Sticky, Identity::Condition(condition)) => {
                self.waived.insert(condition);
            }
            (Timer::Sticky, Identity::Message { .. }) => {}
        }
        true
    }

    /// Drops the timed notices whose time is up.
    pub(super) fn expire(&mut self, now: Instant) -> bool {
        let before = self.notices.len();
        self.notices
            .retain(|notice| !matches!(notice.timer, Timer::Running(at) if at <= now));
        self.notices.len() != before
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.notices
            .iter()
            .filter_map(|notice| match notice.timer {
                Timer::Running(at) => Some(at),
                _ => None,
            })
            .min()
    }

    pub(super) fn copy(&self, id: u64, clipboard: &mut impl Clipboard) -> bool {
        let Some(notice) = self.notice(id) else {
            return false;
        };
        clipboard.write_text(notice.text());
        true
    }
}

/// Where the copy button writes; the app clipboard, or a fake in tests.
pub(crate) trait Clipboard {
    fn write_text(&mut self, text: String);
}
impl Clipboard for gpui::App {
    fn write_text(&mut self, text: String) {
        self.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    }
}
