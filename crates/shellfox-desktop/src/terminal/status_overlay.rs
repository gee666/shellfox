use super::{Backend, TerminalView};
use gpui::{AnyElement, Context, EventEmitter, IntoElement, div, prelude::*, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalRecovery {
    Retry,
    TakeControl,
}

impl EventEmitter<TerminalRecovery> for TerminalView {}

impl TerminalView {
    pub(super) fn render_status_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !matches!(self.backend, Backend::Attached(_))
            || !(self.control_blocked
                || self.failed
                || self.screen.rows == 0
                || self.delivery.recovering)
        {
            return None;
        }
        let palette = crate::theme::Palette::new(
            &format!("#{:06x}", self.theme.accent),
            &format!("#{:06x}", self.theme.background),
        );
        // Control lost or the view stopped: show no stale screen, only the way back.
        let notice = || {
            crate::chrome::pane_notice(palette)
                .id("terminal-status")
                .absolute()
                .inset_0()
                .occlude()
        };
        if self.control_blocked {
            return Some(
                notice()
                    .child("Another client is controlling this terminal")
                    .child(
                        crate::chrome::pane_action("take-terminal", "Take it", palette).on_click(
                            cx.listener(|_, _, _, cx| cx.emit(TerminalRecovery::TakeControl)),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if self.failed {
            // Reconnecting waits until this view has released its attachment.
            return Some(
                notice()
                    .child(
                        crate::chrome::pane_action("reconnect-terminal", "Reconnect", palette)
                            .when(self.detached, |button| {
                                button.on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(TerminalRecovery::Retry)),
                                )
                            })
                            .when(!self.detached, |button| button.opacity(0.5)),
                    )
                    .into_any_element(),
            );
        }
        if self.screen.rows == 0 || self.delivery.recovering {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgb(self.theme.background))
                    .child(crate::renderer::terminal_loading(palette.accent))
                    .into_any_element(),
            );
        }
        None
    }
}
