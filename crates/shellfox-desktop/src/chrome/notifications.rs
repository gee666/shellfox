//! The one place errors, warnings and notices show: a stack at the bottom
//! right of the window. Timed notices pause while hovered; sticky ones stay
//! until closed or until their condition resolves.
use crate::{root::Root, terminal::TerminalNotice};
use gpui::Context;
use std::time::Instant;

mod app_wide;
mod store;
mod view;
pub(crate) use app_wide::{hold_everywhere, release_everywhere};
use store::{ACCESS_LIFETIME, Level, Pushed, Spec};
pub(crate) use store::{Action, Condition, Notifications};

impl Notifications {
    fn update_access<'a>(
        &mut self,
        pending: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Option<String> {
        let pending: Vec<_> = pending.into_iter().collect();
        let mut added = pending
            .iter()
            .filter(|(id, _)| !self.pending_access.contains(*id));
        let first = added.next().map(|(_, host)| *host);
        let count = added.count() + usize::from(first.is_some());
        self.pending_access = pending.into_iter().map(|(id, _)| id.to_owned()).collect();
        match (count, first) {
            (1, Some(host)) => Some(format!("{host} wants to connect")),
            (count, _) if count > 1 => Some(format!("{count} devices want to connect")),
            _ => None,
        }
    }
}

impl Root {
    pub(crate) fn notify_info(&mut self, cx: &mut Context<Self>, message: impl Into<String>) {
        self.publish(Spec::message(Level::Info, None, None, message.into()), cx);
    }

    pub(crate) fn update_pending_access<'a>(
        &mut self,
        pending: impl IntoIterator<Item = (&'a str, &'a str)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = self.notifications.update_access(pending) {
            let spec = Spec::message(Level::Info, None, None, message)
                .action(Some(Action::ReviewAccess))
                .lifetime(ACCESS_LIFETIME);
            self.publish(spec, cx);
        }
    }

    pub(crate) fn pending_access_count(&self) -> usize {
        self.notifications.pending_access.len()
    }

    pub(crate) fn notify_error(
        &mut self,
        key: Option<String>,
        code: Option<String>,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.publish(Spec::message(Level::Error, key, code, message.into()), cx);
    }

    /// A peer's message shows its first line; the copy button has all of it.
    pub(crate) fn notify_machine_error(&mut self, message: &str, cx: &mut Context<Self>) {
        let line = machine_notice_line(message);
        let details = (line != message).then(|| message.to_owned());
        let spec = Spec::message(Level::Error, None, None, line.to_owned()).details(details);
        self.publish(spec, cx);
    }

    pub(crate) fn notify_operation_error(&mut self, error: &anyhow::Error, cx: &mut Context<Self>) {
        let (code, message) = operation_message(error);
        self.notify_error(None, code, message, cx);
    }

    /// A sticky notice with the host's short message; the copy has the whole chain.
    pub(crate) fn raise_operation_failure(
        &mut self,
        condition: Condition,
        what: &str,
        error: &anyhow::Error,
        cx: &mut Context<Self>,
    ) {
        let (_, message) = operation_message(error);
        let chain = format!("{error:#}");
        let details = (chain != message).then_some(chain);
        self.notifications
            .raise_detailed(condition, format!("{what}: {message}"), details);
        cx.notify();
    }

    fn publish(&mut self, spec: Spec, cx: &mut Context<Self>) {
        if self.notifications.push(spec, Instant::now()) != Pushed::Suppressed {
            self.schedule_notice_expiry(cx);
            cx.notify();
        }
    }

    /// Wakes when the next timed notice is due. Notices pushed without a
    /// context get their wake at the next render.
    pub(super) fn schedule_notice_expiry(&mut self, cx: &mut Context<Self>) {
        let Some(deadline) = self.notifications.next_deadline() else {
            return;
        };
        if self.notifications.wake.is_some_and(|wake| wake <= deadline) {
            return;
        }
        self.notifications.wake = Some(deadline);
        cx.spawn(async move |root, cx| {
            let delay = deadline.saturating_duration_since(Instant::now());
            cx.background_executor().timer(delay).await;
            let _ = root.update(cx, |root, cx| {
                if root.notifications.wake == Some(deadline) {
                    root.notifications.wake = None;
                }
                if root.notifications.expire(Instant::now()) {
                    cx.notify();
                }
                root.schedule_notice_expiry(cx);
            });
        })
        .detach();
    }

    /// Moves the terminal views' messages into the stack.
    pub(crate) fn collect_terminal_notices(&mut self, cx: &mut Context<Self>) {
        let views: Vec<_> = self
            .tabs
            .views
            .values()
            .chain(self.peer_ui.v1_views.values())
            .chain(&self.fixture)
            .cloned()
            .collect();
        let mut posted = false;
        for view in views {
            for notice in view.update(cx, |view, _| view.take_notices()) {
                match notice {
                    TerminalNotice::Error(message) => self.notifications.error(message),
                    TerminalNotice::Info(message) => self.notifications.info(message),
                }
                posted = true;
            }
        }
        if posted {
            self.schedule_notice_expiry(cx);
            cx.notify();
        }
    }

    /// Peers that refused this device keep a notice until they accept it.
    pub(crate) fn hold_peer_notices(&mut self) -> bool {
        use crate::peers::source::Phase;
        let refused = self
            .peers
            .peers
            .iter()
            .filter(|(_, peer)| peer.phase == Phase::Rejected)
            .map(|(id, peer)| {
                let reason = peer
                    .error
                    .clone()
                    .unwrap_or_else(|| crate::peers::sidebar::ACCESS_DENIED.into());
                (
                    id.as_str().to_owned(),
                    format!("{}: {reason}", peer.hostname),
                )
            })
            .collect();
        self.notifications.hold_peers(refused)
    }
}

fn machine_notice_line(message: &str) -> &str {
    let line = message.lines().next().unwrap_or_default();
    let mut utf16 = 0;
    let end = line
        .char_indices()
        .find_map(|(index, character)| {
            utf16 += character.len_utf16();
            (utf16 > 200).then_some(index)
        })
        .unwrap_or(line.len());
    &line[..end]
}

/// The host's own message and code when it sent one, else the whole chain.
fn operation_message(error: &anyhow::Error) -> (Option<String>, String) {
    if let Some(error) = error.downcast_ref::<shellfox_core::Error>() {
        (error_code(error.code), error.message.clone())
    } else if let Some(failure) =
        error.downcast_ref::<shellfox_service::local::LocalRequestFailure>()
    {
        (
            error_code(failure.error.code),
            failure.error.message.clone(),
        )
    } else {
        (None, format!("Host operation failed: {error:#}"))
    }
}

fn error_code(code: impl serde::Serialize) -> Option<String> {
    serde_json::to_value(code).ok()?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests;
