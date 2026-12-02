use super::store::{Action, Level, Notice};
use crate::{
    accessibility::Role,
    assets::{icon_button_sized, tooltip},
    host_stall,
    root::Root,
    theme::Palette,
};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use std::time::Instant;

const ERROR_RGB: u32 = 0xfc8397;

/// What a notice's text button does.
#[derive(Clone, Copy)]
enum Click {
    Review,
    AskRestart,
    Restart,
    CancelRestart,
}
impl Click {
    fn of(action: Action) -> &'static [(Self, &'static str)] {
        match action {
            Action::ReviewAccess => &[(Self::Review, "Review")],
            Action::AskRestartHost => &[(Self::AskRestart, "Restart…")],
            Action::RestartHost => &[(Self::Restart, "Restart"), (Self::CancelRestart, "Cancel")],
        }
    }
}

impl Root {
    pub(crate) fn render_notices(
        &mut self,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.notifications.expire(Instant::now());
        self.schedule_notice_expiry(cx);
        let focus = self.notifications.selection.start_frame(cx);
        let width = (window.viewport_size().width - px(24.)).min(px(360.));
        let notices: Vec<_> = self
            .notifications
            .notices()
            .iter()
            .map(|notice| self.render_notice(notice, palette, cx))
            .collect();
        div()
            .absolute()
            .right(px(12.))
            .bottom(px(12.))
            .max_w(width)
            .track_focus(&focus)
            .on_key_down(self.notifications.selection.keys())
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(notices)
            .into_any_element()
    }

    fn render_notice(&self, notice: &Notice, palette: Palette, cx: &Context<Self>) -> AnyElement {
        let id = notice.id;
        let sticky = notice.level == Level::Sticky;
        let error = palette.status_color(ERROR_RGB);
        let text = if notice.count > 1 {
            format!("{} ({})", notice.message, notice.count)
        } else {
            notice.message.clone()
        };
        let highlight = gpui::Hsla {
            a: 0.35,
            ..palette.accent
        };
        let mut body = div()
            .min_w_0()
            .flex_1()
            .min_h(px(24.))
            .flex()
            .flex_col()
            .justify_center()
            .cursor_text()
            .child(self.notifications.selection.text(text.clone(), highlight));
        body.style().align_self = Some(gpui::AlignSelf::Center);
        let role = if notice.level == Level::Info {
            Role::Status
        } else {
            Role::Alert
        };
        let key = format!("chrome/notice/{id}");
        div()
            .id(SharedString::from(format!("notice-{id}")))
            .min_w_0()
            .relative()
            .occlude()
            .flex()
            .items_start()
            .gap(px(4.))
            .py(px(6.))
            .pr(px(6.))
            .pl(px(13.))
            .text_size(px(12.))
            .line_height(px(16.))
            .bg(palette.panel)
            .border_1()
            .border_color(if sticky { error } else { palette.border })
            .rounded(px(6.))
            .overflow_hidden()
            .shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.4),
                offset: gpui::point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
            }])
            .when(notice.level == Level::Info, |toast| {
                toast.text_color(palette.muted)
            })
            .on_hover(cx.listener(move |root, inside: &bool, _, cx| {
                if root.notifications.hover(id, *inside, Instant::now()) {
                    root.schedule_notice_expiry(cx);
                }
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(if sticky { 3. } else { 2. }))
                    .bg(match notice.level {
                        Level::Info => palette.border,
                        Level::Error | Level::Sticky => error,
                    }),
            )
            .child(self.semantic_region(&key, role, text, body))
            .children(notice.action.into_iter().flat_map(|action| {
                Click::of(action)
                    .iter()
                    .enumerate()
                    .map(|(index, &(click, label))| {
                        self.notice_button((id, index), click, label, palette, cx)
                    })
            }))
            .child(self.workspace_button(
                &format!("{key}/copy"),
                "Copy notice",
                icon_control(format!("copy-notice-{id}"), "copy", "Copy", palette).on_click(
                    cx.listener(move |root, _, _, cx| {
                        if root.notifications.copy(id, &mut **cx) {
                            root.notify_info(cx, "Copied");
                        }
                    }),
                ),
            ))
            .child(self.workspace_button(
                &format!("{key}/close"),
                "Close notice",
                icon_control(format!("close-notice-{id}"), "close", "Close", palette).on_click(
                    cx.listener(move |root, _, _, cx| {
                        if root.notifications.close(id, Instant::now()) {
                            cx.notify();
                        }
                    }),
                ),
            ))
            .into_any_element()
    }

    fn notice_button(
        &self,
        (id, index): (u64, usize),
        click: Click,
        label: &'static str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut button = div()
            .id(SharedString::from(format!("notice-{id}-action-{index}")))
            .ml(px(4.))
            .px(px(7.))
            .py(px(3.))
            .rounded(px(4.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .text_size(px(11.))
            .text_color(palette.accent)
            .cursor_pointer()
            .hover(|style| style.bg(palette.hover))
            .child(label)
            .on_click(cx.listener(move |root, _, window, cx| {
                match click {
                    Click::Review => {
                        root.review_access_requests(window, cx);
                        root.notifications.close(id, Instant::now());
                    }
                    Click::AskRestart => {
                        let warning = host_stall::RESTART_WARNING;
                        root.notifications
                            .revise(id, warning, Some(Action::RestartHost));
                    }
                    Click::CancelRestart => {
                        let waiting = host_stall::WAITING;
                        root.notifications
                            .revise(id, waiting, Some(Action::AskRestartHost));
                    }
                    Click::Restart => host_stall::restart(cx),
                }
                cx.notify();
            }));
        button.style().align_self = Some(gpui::AlignSelf::Center);
        let name = match click {
            Click::Review => "Review access requests",
            Click::AskRestart | Click::Restart => "Restart the host",
            Click::CancelRestart => "Cancel restart",
        };
        self.workspace_button(&format!("chrome/notice/{id}/action-{index}"), name, button)
    }
}

fn icon_control(
    id: String,
    icon: &'static str,
    label: &'static str,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    icon_button_sized(id, icon, 24., 14., palette).tooltip(tooltip(label, palette))
}
