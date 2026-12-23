use super::{Backend, TerminalView, clipboard::CopyTarget, runtime::Pending};
use crate::input::{self, ClipboardAction, mac_select_all, page_scroll};
use gpui::{Context, KeyDownEvent, KeyUpEvent, Window};
use shellfox_ghostty_vt::key::KeyAction;
use shellfox_ghostty_vt::{Selection, ViewportPoint};
use shellfox_runtime::Command;

const PASTE_CHUNK: usize = shellfox_runtime::MAX_INPUT_PAYLOAD_BYTES - 1024;

impl TerminalView {
    fn paste(&mut self, cx: &mut Context<Self>) {
        self.paste_text(cx.read_from_clipboard().and_then(|item| item.text()));
    }

    /// Sends text through the normal paste path, which brackets it when the app asks.
    pub(super) fn paste_text(&mut self, text: Option<String>) {
        if self.failed || self.closing {
            return;
        }
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            // Each piece fits one input write; the host takes them in order.
            for text in shellfox_ghostty_vt::paste_chunks(&text, PASTE_CHUNK) {
                if let Some(lease) = self.lease {
                    if !self.submit(
                        Command::Paste {
                            lease,
                            text: text.to_owned(),
                        },
                        Pending::Applied,
                    ) {
                        break;
                    }
                } else if let Err(error) = self.peer_paste(text) {
                    self.reject(error);
                    break;
                }
            }
        }
    }

    /// The macOS Edit menu items, for the focused terminal.
    pub(super) fn menu_copy(
        &mut self,
        _: &crate::app_menu::Copy,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selection(cx);
    }

    pub(super) fn menu_paste(
        &mut self,
        _: &crate::app_menu::Paste,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paste(cx);
    }

    pub(super) fn menu_select_all(
        &mut self,
        _: &crate::app_menu::SelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select(Some(Selection::All), cx);
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.link_menu_key(event, window, cx) {
            return;
        }
        let bit = input::clipboard_key_bit(&event.keystroke.key);
        match input::clipboard_shortcut(&event.keystroke) {
            Some(ClipboardAction::Copy) => {
                self.clipboard_keys |= bit;
                self.copy_selection(cx);
                cx.stop_propagation();
            }
            Some(ClipboardAction::Paste) => {
                self.clipboard_keys |= bit;
                self.paste(cx);
                cx.stop_propagation();
            }
            None => {
                if cfg!(target_os = "macos") && mac_select_all(&event.keystroke) {
                    self.select(Some(Selection::All), cx);
                    cx.stop_propagation();
                } else if let Some(delta) = page_scroll(&event.keystroke, self.screen.rows) {
                    self.scroll_lines(delta, cx);
                    cx.stop_propagation();
                } else if let Some(key) = input::key_event(
                    &event.keystroke,
                    if event.is_held {
                        KeyAction::Repeat
                    } else {
                        KeyAction::Press
                    },
                ) {
                    self.send_key(key);
                    cx.stop_propagation();
                }
            }
        }
        cx.notify();
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let bit = input::clipboard_key_bit(&event.keystroke.key);
        if self.clipboard_keys & bit != 0
            || input::clipboard_shortcut(&event.keystroke).is_some()
            || page_scroll(&event.keystroke, self.screen.rows).is_some()
        {
            self.clipboard_keys &= !bit;
            cx.stop_propagation();
        }
    }

    pub(super) fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        self.copy_selection_to(CopyTarget::Clipboard, cx)
    }

    pub(super) fn copy_selection_to(&mut self, target: CopyTarget, cx: &mut Context<Self>) -> bool {
        if self.failed {
            return false;
        }
        self.send_dragged_selection(cx);
        let selected = self.has_selection();
        let text = match &mut self.backend {
            Backend::Fixture(terminal) => Some(terminal.copy_selection()),
            Backend::Peer(peer) => Some(peer.terminal.view_copy(&mut peer.presentation)),
            Backend::Attached(_) => None,
        };
        if let Some(text) = text {
            match text {
                Ok(Some(text)) => {
                    target.write(text, cx);
                    return true;
                }
                Ok(None) => return false,
                Err(error) => {
                    self.fail(error);
                    cx.notify();
                    return false;
                }
            }
        } else if let Backend::Attached(connection) = &self.backend {
            let view = connection.access.presentation_lease();
            self.submit(
                Command::Presentation {
                    view,
                    action: shellfox_runtime::PresentationAction::Copy,
                },
                Pending::Copy(target),
            );
        }
        selected
    }

    pub(super) fn begin_pointer_selection(
        &mut self,
        point: ViewportPoint,
        clicks: usize,
        mods: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if mods.shift && !self.mouse_tracking {
            if let Some((start, rectangle)) = self.selection_anchor() {
                self.selection_drag.begin(start, rectangle);
                if self.selection_drag.extend(point) {
                    cx.notify();
                } else {
                    self.select(None, cx);
                }
            }
            return;
        }
        match clicks {
            2 | 3 => {
                let selection = if clicks == 2 {
                    Selection::Word(point)
                } else {
                    Selection::Line(point)
                };
                self.select(Some(selection), cx);
                self.publish_primary(cx);
            }
            1 => {
                self.select(None, cx);
                self.selection_drag
                    .begin(point, mods.alt && !cfg!(target_os = "macos"));
                self.link_press = Some(point);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_page_keys_scroll_one_row_less_than_the_viewport() {
        for (key, expected) in [
            ("shift-pageup", Some(-23)),
            ("ctrl-shift-pagedown", Some(23)),
            ("ctrl-pageup", None),
            ("shift-up", None),
        ] {
            assert_eq!(
                page_scroll(&gpui::Keystroke::parse(key).unwrap(), 24),
                expected
            );
        }
    }
}
