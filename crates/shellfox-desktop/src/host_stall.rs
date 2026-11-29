//! A host that stops answering for a while is waited for, never ended: its
//! terminals and the programs in them are worth more than a responsive UI.
//! A sticky notice in every window says so and goes away once the host
//! answers again.
use crate::{
    chrome::{Action, Condition},
    root::Root,
};
use gpui::App;

/// Unanswered pings in a row before the notice shows.
pub(crate) const MISSED_PINGS: u32 = 3;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Stalled,
    Answering,
}

/// Counts unanswered pings; reports when the host stalls and when it is back.
#[derive(Default)]
pub(crate) struct Responsiveness {
    missed: u32,
}
impl Responsiveness {
    pub(crate) fn ping(&mut self, answered: bool) -> Option<Change> {
        let stalled = self.missed >= MISSED_PINGS;
        self.missed = if answered { 0 } else { self.missed + 1 };
        match (stalled, self.missed >= MISSED_PINGS) {
            (false, true) => Some(Change::Stalled),
            (true, false) => Some(Change::Answering),
            _ => None,
        }
    }
}

pub(crate) const WAITING: &str = "The Shellfox host isn't answering. Waiting for it…";
pub(crate) const RESTART_WARNING: &str =
    "Restarting ends every terminal and the programs running in them.";

pub(crate) fn apply(change: Change, cx: &mut App) {
    match change {
        Change::Stalled => {
            eprintln!("Shellfox host isn't answering; waiting for it.");
            // Only a host this UI started can be restarted from here.
            let action = crate::host_process::started_host().then_some(Action::AskRestartHost);
            each_root(cx, |root| {
                root.notifications
                    .hold(Condition::HostStall, WAITING.into(), action)
            });
        }
        Change::Answering => {
            eprintln!("Shellfox host answers again.");
            hide(cx);
        }
    }
}

/// Takes the notice down, if it is still up.
pub(crate) fn hide(cx: &mut App) {
    each_root(cx, |root| root.notifications.release(&Condition::HostStall));
}

/// Ends the hung host, which can't stop in order, and starts a fresh UI and host.
pub(crate) fn restart(cx: &mut App) {
    crate::host_process::announce_quit();
    crate::host_process::kill_started();
    crate::host_lost::relaunch(cx);
}

fn each_root(cx: &mut App, mut update: impl FnMut(&mut Root) -> bool) {
    for window in cx.windows() {
        if let Some(root) = window.downcast::<Root>() {
            let _ = root.update(cx, |root, _, cx| {
                if update(root) {
                    cx.notify();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stall_shows_after_three_misses_and_clears_on_the_next_answer() {
        let mut host = Responsiveness::default();
        let changes: Vec<_> = [
            true, false, false, true, false, false, false, false, true, true,
        ]
        .into_iter()
        .map(|answered| host.ping(answered))
        .collect();
        assert_eq!(
            changes,
            [
                None,
                None,
                None,
                None,
                None,
                None,
                Some(Change::Stalled),
                None,
                Some(Change::Answering),
                None,
            ]
        );
    }
}
