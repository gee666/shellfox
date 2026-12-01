use super::*;
use gpui::{AnyElement, div, prelude::*, px, rgb};

impl TerminalView {
    pub(in crate::terminal) fn peer_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Backend::Peer(peer) = &self.backend else {
            return None;
        };
        // The workspace owns machine-wide connection states. This overlay is
        // only for a terminal on a connected machine that has not attached yet.
        if peer.binding.state().status != ConnectionStatus::Connected {
            return None;
        }
        let palette = crate::theme::Palette::new(
            &format!("#{:06x}", self.theme.accent),
            &format!("#{:06x}", self.theme.background),
        );
        let panel = || {
            div()
                .id("peer-terminal-status")
                .absolute()
                .inset_0()
                .bg(rgb(self.theme.background))
                .text_color(palette.muted)
                .text_size(px(12.))
        };
        let action = |label, cx: &mut Context<Self>| {
            crate::chrome::pane_action("peer-terminal-action", label, palette).on_click(
                cx.listener(|view, _, window, cx| {
                    if let Some(peer) = view.peer_mut() {
                        if matches!(peer.state, State::Unavailable) {
                            peer.state = State::Offline;
                            view.poll_peer(cx);
                        } else {
                            view.take_peer_control(cx);
                        }
                    }
                    view.focus.focus(window);
                    cx.notify();
                }),
            )
        };
        // No stale screen behind a lost terminal, only the way back.
        let centered = || {
            crate::chrome::pane_notice(palette)
                .id("peer-terminal-status")
                .absolute()
                .inset_0()
                .occlude()
        };
        match &peer.state {
            State::Offline | State::Attaching(_) => Some(
                panel()
                    .child(crate::renderer::terminal_loading(palette.accent))
                    .into_any_element(),
            ),
            State::Blocked(_) => Some(
                centered()
                    .child("Another client is controlling this terminal")
                    .child(action("Take it", cx))
                    .into_any_element(),
            ),
            State::Unavailable => {
                Some(centered().child(action("Reconnect", cx)).into_any_element())
            }
            State::Attached { .. } => None,
        }
    }
}
