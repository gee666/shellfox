//! The local host's resource guard: its level in the sidebar, a short log, and
//! the messages it holds back while a user is typing in an agent tab.
mod model;
mod view;

use crate::{host_client::HostClient, root::Root};
use gpui::{Context, Window};
pub(crate) use model::GuardUi;
use shellfox_service::native::{NativeAction, NativeResponse};
use std::time::Duration;

const POLL: Duration = Duration::from_secs(2);

impl Root {
    /// Follows `resourceGuard.enabled`. Polls the host only while it is on.
    pub(crate) fn apply_resource_guard(
        &mut self,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.host.clone() else {
            return;
        };
        if !self.resource_guard.set_enabled(enabled) {
            return;
        }
        if enabled {
            self.resource_guard.task = Some(poll(client, window, cx));
        }
        cx.notify();
    }
}

fn poll(client: HostClient, window: &Window, cx: &mut Context<Root>) -> gpui::Task<()> {
    cx.spawn_in(window, async move |root, cx| {
        loop {
            let status = match client.execute(NativeAction::ResourceGuard).await {
                Ok(NativeResponse::ResourceGuard(status)) => Some(*status),
                _ => None,
            };
            let running = root.update(cx, |root, cx| {
                if let Some(status) = status
                    && root.resource_guard.accept(status)
                {
                    cx.notify();
                }
                !root.close.closing
            });
            if !matches!(running, Ok(true)) {
                return;
            }
            cx.background_executor().timer(POLL).await;
        }
    })
}
