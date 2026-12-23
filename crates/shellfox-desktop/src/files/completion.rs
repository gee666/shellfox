mod view;

use super::list::ListingError;
use crate::{
    dialogs::directory::completion::{Accepted, Completion, Query},
    field::Field,
    root::Root,
};
use gpui::{App, Context, Entity, FocusHandle, ScrollHandle, Subscription, Window};
use std::{cell::RefCell, time::Duration};
pub(crate) use view::{completion_key, completion_list};

pub(crate) struct BrowserFocus {
    pub region: FocusHandle,
    pub toggle: FocusHandle,
    pub line: FocusHandle,
    pub browse: FocusHandle,
}

impl BrowserFocus {
    pub fn new(cx: &App) -> Self {
        Self {
            region: cx.focus_handle(),
            toggle: cx.focus_handle(),
            line: cx.focus_handle(),
            browse: cx.focus_handle(),
        }
    }
}

#[derive(Default)]
pub(crate) struct FileCompletion {
    pub state: Completion,
    pub scroll: ScrollHandle,
    pub seen: (String, bool),
    focus_subscriptions: RefCell<Option<[Subscription; 2]>>,
}

impl FileCompletion {
    pub(crate) fn track_focus(
        &self,
        field: &Entity<Field>,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        let mut subscriptions = self.focus_subscriptions.borrow_mut();
        if subscriptions.is_some() {
            return;
        }
        let focus = field.read(cx).edit_focus();
        let id = field.entity_id();
        let on_focus = cx.on_focus(&focus, window, move |root, _, cx| {
            if let Some(files) = root
                .files
                .panel
                .as_mut()
                .filter(|files| files.location.entity_id() == id)
            {
                files.completion.state.reset();
                root.query_file_matches(Query::Typed, cx);
            }
        });
        let on_blur = cx.on_blur(&focus, window, move |root, _, cx| {
            if let Some(files) = root
                .files
                .panel
                .as_mut()
                .filter(|files| files.location.entity_id() == id)
            {
                files.completion.state.dismiss();
                cx.notify();
            }
        });
        *subscriptions = Some([on_focus, on_blur]);
    }
}

impl Root {
    pub(super) fn file_location_changed(&mut self, field: Entity<Field>, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files.panel else {
            return;
        };
        if files.location != field {
            return;
        }
        let field = field.read(cx);
        let input = (field.text.clone(), field.is_composing());
        if input == files.completion.seen {
            return;
        }
        files.completion.seen = input;
        files.completion.state.reset();
        if files.busy() {
            return;
        }
        if files
            .listing_error
            .as_ref()
            .is_some_and(|error| error.retry.is_none())
        {
            files.listing_error = None;
        }
        files.missing_folder = None;
        self.query_file_matches(Query::Typed, cx);
    }

    pub(crate) fn reopen_file_completion(&mut self, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files.panel else {
            return;
        };
        if files.completion.state.reopen() {
            files.completion.state.reset();
            self.query_file_matches(Query::Typed, cx);
        }
    }

    pub(crate) fn file_completion_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(files) = &mut self.files.panel else {
            return false;
        };
        if files.busy()
            || files.missing_folder.is_some()
            || !files.location.read(cx).is_focused(window)
        {
            return false;
        }
        let input = &files.location.read(cx).text;
        match key {
            "escape" => files.completion.state.dismiss(),
            "up" | "down" if files.completion.state.move_active(input, key == "up") => {
                if let Some(active) = files.completion.state.active() {
                    files.completion.scroll.scroll_to_item(active);
                }
            }
            "tab" if shift && files.backend.is_local() => {
                files.completion.state.dismiss();
                window.focus(&files.browser_focus.browse);
            }
            "tab" if !shift => {
                if files.completion.state.dismissed {
                    files.completion.state.reset();
                }
                if let Some(accepted) = files.completion.state.tab(input) {
                    self.accept_file_match(accepted, cx);
                } else {
                    self.query_file_matches(Query::Tab, cx);
                }
            }
            "enter" => {
                if let Some(accepted) = files.completion.state.choose(input, None) {
                    self.accept_file_match(accepted, cx);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(crate) fn choose_file_completion(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = self.files.panel.as_mut().filter(|files| !files.busy()) else {
            return;
        };
        let input = &files.location.read(cx).text;
        if let Some(accepted) = files.completion.state.choose(input, Some(index)) {
            files.location.read(cx).focus(window);
            self.accept_file_match(accepted, cx);
            cx.notify();
        }
    }

    fn query_file_matches(&mut self, reason: Query, cx: &mut Context<Self>) {
        if !self.files_source_current() {
            return;
        }
        let Some(files) = &mut self.files.panel else {
            return;
        };
        if !files.visible
            || !files.browser
            || files.busy()
            || files.missing_folder.is_some()
            || files.location.read(cx).is_composing()
        {
            return;
        }
        let path = files.location.read(cx).text.clone();
        files.completion.state.cancel();
        let ticket = files.completion.state.ticket;
        let epoch = files.source_epoch;
        let backend = files.backend.clone();
        let worker = backend.clone();
        let target = path.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(120));
        cx.spawn(async move |root, cx| {
            if reason == Query::Typed {
                timer.await;
            }
            // A rejected partial prefix must never be sent to the peer after a later edit or Go.
            let matches_current = |root: &Root, cx: &gpui::App| {
                root.files_result_current(epoch, &backend)
                    && root.files.panel.as_ref().is_some_and(|files| {
                        files.visible
                            && files.browser
                            && !files.busy()
                            && files.completion.state.ticket == ticket
                            && files.location.read(cx).text == path
                            && !files.location.read(cx).is_composing()
                    })
            };
            if !root
                .update(cx, |root, cx| matches_current(root, cx))
                .unwrap_or(false)
            {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { worker.complete(&target).await })
                .await;
            let _ = root.update(cx, |root, cx| {
                if !matches_current(root, cx) {
                    return;
                }
                let Some(files) = &mut root.files.panel else {
                    return;
                };
                let tab = reason == Query::Tab;
                let mut accepted = None;
                match result {
                    Ok(matches) => {
                        files.completion.state.arrive(matches, reason);
                        files.completion.scroll.set_offset(Default::default());
                        if tab {
                            accepted = files.completion.state.tab(&path);
                            if accepted.is_none() {
                                files.listing_error =
                                    Some(ListingError::message("No matching folders"));
                            }
                        }
                    }
                    Err(error) if tab => {
                        files.listing_error = Some(ListingError::message(error.to_string()));
                    }
                    Err(_) => {}
                }
                if let Some(accepted) = accepted {
                    root.accept_file_match(accepted, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn accept_file_match(&mut self, accepted: Accepted, cx: &mut Context<Self>) {
        let Some(files) = &mut self.files.panel else {
            return;
        };
        let Accepted { value, enter } = accepted;
        files.completion.seen = (value.clone(), false);
        files
            .location
            .update(cx, |field, cx| field.set_text(value, cx));
        if enter {
            self.query_file_matches(Query::Inside, cx);
        } else if let Some(active) = files.completion.state.active() {
            files.completion.scroll.scroll_to_item(active);
        }
    }
}
