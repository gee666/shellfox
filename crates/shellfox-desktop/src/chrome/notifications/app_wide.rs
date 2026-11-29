//! Conditions of the whole app, such as a stalled host, reach every window,
//! including windows that open while the condition holds.
use super::{Action, Condition};
use crate::root::Root;
use gpui::{App, Global};

#[derive(Default)]
struct Held(Vec<(Condition, String, Option<Action>)>);
impl Global for Held {}

pub(crate) fn hold_everywhere(
    condition: Condition,
    message: &str,
    action: Option<Action>,
    cx: &mut App,
) {
    let held = cx.default_global::<Held>();
    held.0.retain(|(current, ..)| *current != condition);
    held.0.push((condition.clone(), message.to_owned(), action));
    each_root(cx, |root| {
        root.notifications
            .hold(condition.clone(), message.to_owned(), action)
    });
}

pub(crate) fn release_everywhere(condition: &Condition, cx: &mut App) {
    if cx.has_global::<Held>() {
        cx.global_mut::<Held>()
            .0
            .retain(|(current, ..)| current != condition);
    }
    each_root(cx, |root| root.notifications.release(condition));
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

impl Root {
    /// A new window shows what already holds for the app.
    pub(crate) fn hold_app_conditions(&mut self, cx: &App) {
        for (condition, message, action) in cx.try_global::<Held>().into_iter().flat_map(|h| &h.0) {
            self.notifications
                .hold(condition.clone(), message.clone(), *action);
        }
    }
}
