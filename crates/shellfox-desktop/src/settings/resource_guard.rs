use super::{
    controls::{self, Action},
    *,
};
use shellfox_core::{DEFAULT_RESOURCE_GUARD_YAML, ResourceGuardConfig, ResourceGuardSettings};

/// The inline YAML editor under the "Resource guard" switch.
pub(super) struct Editor {
    pub text: Entity<Field>,
    /// The YAML the text was last synced to; text that differs is an unsaved edit.
    saved: String,
    /// A local validation error and the text it belongs to.
    failed: Option<(String, String)>,
}
impl Editor {
    pub fn new(cx: &mut App) -> Self {
        Self {
            text: Field::settings_textarea(String::new(), cx),
            saved: String::new(),
            failed: None,
        }
    }
    fn unsaved(&self, cx: &App) -> bool {
        self.text.read(cx).text != self.saved
    }
    /// The local error while the text is still the one that failed.
    fn issue(&self, cx: &App) -> Option<String> {
        let text = &self.text.read(cx).text;
        self.failed
            .as_ref()
            .filter(|(failed, _)| failed == text)
            .map(|(_, message)| message.clone())
    }
    /// Follows the saved YAML unless the user has an unsaved edit.
    pub fn sync(&mut self, settings: &ResourceGuardSettings, cx: &mut App) {
        let field = self.text.read(cx);
        if field.is_composing() {
            return;
        }
        if let Some(text) = follow(&field.text, &self.saved, settings.yaml()) {
            self.text.update(cx, |field, cx| field.set_text(text, cx));
        }
        self.saved = settings.yaml().to_owned();
    }
}

fn follow(text: &str, saved: &str, next: &str) -> Option<String> {
    (text == saved && text != next).then(|| next.to_owned())
}

/// What Save stores. The shipped default is kept as `None` so it tracks new versions.
fn settings_for(enabled: bool, text: &str) -> Result<ResourceGuardSettings, String> {
    ResourceGuardConfig::parse(text).map_err(|error| error.to_string())?;
    Ok(ResourceGuardSettings {
        enabled,
        config: (text != DEFAULT_RESOURCE_GUARD_YAML).then(|| text.to_owned()),
    })
}

fn toggled(guard: &ResourceGuardSettings) -> ResourceGuardSettings {
    ResourceGuardSettings {
        enabled: !guard.enabled,
        config: guard.config.clone(),
    }
}

impl SettingsPanel {
    pub(super) fn resource_guard_pending(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            draft
                .inflight
                .as_ref()
                .is_some_and(|patch| patch.resource_guard.is_some())
        })
    }
    pub(super) fn resource_guard_available(&self, action: &Action, cx: &App) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        let editor = &self.resource_guard;
        match action {
            Action::SaveResourceGuard => !self.resource_guard_pending() && editor.unsaved(cx),
            Action::ResetResourceGuard => {
                !self.resource_guard_pending()
                    && (draft.value.resource_guard.config.is_some()
                        || editor.text.read(cx).text != DEFAULT_RESOURCE_GUARD_YAML)
            }
            _ => true,
        }
    }
    pub(super) fn sync_resource_guard(&mut self, cx: &mut App) {
        if let Some(draft) = &self.draft {
            self.resource_guard.sync(&draft.value.resource_guard, cx);
        }
    }
    pub(super) fn toggle_resource_guard(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = &self.draft {
            let guard = toggled(&draft.value.resource_guard);
            self.stage(
                SettingsPatch {
                    resource_guard: Some(guard),
                    ..Default::default()
                },
                cx,
            );
        }
    }
    pub(super) fn save_resource_guard(&mut self, cx: &mut Context<Self>) {
        if self.operations.frozen() || self.resource_guard_pending() {
            return;
        }
        let Some(draft) = &self.draft else {
            return;
        };
        let text = self.resource_guard.text.read(cx).text.clone();
        let patch = settings_for(draft.value.resource_guard.enabled, &text).and_then(|guard| {
            let patch = SettingsPatch {
                resource_guard: Some(guard),
                ..Default::default()
            };
            draft
                .value
                .patched(patch.clone())
                .map(|_| patch)
                .map_err(|error| error.to_string())
        });
        match patch {
            Ok(patch) => {
                self.resource_guard.failed = None;
                self.stage(patch, cx);
                self.sync_resource_guard(cx);
            }
            Err(message) => self.resource_guard.failed = Some((text, message)),
        }
        cx.notify();
    }
    pub(super) fn reset_resource_guard(&mut self, cx: &mut Context<Self>) {
        if self.operations.frozen() || self.resource_guard_pending() {
            return;
        }
        self.resource_guard.text.update(cx, |field, cx| {
            field.set_text(DEFAULT_RESOURCE_GUARD_YAML.into(), cx)
        });
        self.save_resource_guard(cx);
    }
    pub(super) fn resource_guard_section(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette;
        let Some(guard) = self
            .draft
            .as_ref()
            .map(|draft| draft.value.resource_guard.clone())
        else {
            return div();
        };
        let toggle = self.toggle(
            "resource-guard".into(),
            guard.enabled,
            Action::ToggleResourceGuard,
            cx,
        );
        let mut section = controls::section(p)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(toggle)
                    .child("Resource guard"),
            )
            .child(
                controls::hint(
                    "Warns agents when memory or disk runs low; kills a process when critical.",
                    p,
                )
                .mt(px(6.)),
            );
        if guard.enabled {
            let field = self.resource_guard.text.clone();
            let field = self.bind_field(field, "Resource guard config", None, cx);
            let focused = field.read(cx).is_focused(window);
            let scroll = field.read(cx).scroll.clone();
            section = section.child(
                div()
                    .h(px(360.))
                    .overflow_hidden()
                    .bg(p.input_bg)
                    .border_1()
                    .border_color(if focused { p.accent } else { p.input_border })
                    .rounded(px(4.))
                    .child(
                        div()
                            .id("resource-guard-config")
                            .size_full()
                            .track_scroll(&scroll)
                            .overflow_y_scroll()
                            .child(field),
                    ),
            );
            if let Some(issue) = self.resource_guard.issue(cx) {
                section = section.child(controls::error(issue));
            }
            let reset = self.text_button(
                "reset-resource-guard",
                "Reset to defaults",
                Action::ResetResourceGuard,
                cx,
            );
            let save = self.button("save-resource-guard", "Save", Action::SaveResourceGuard, cx);
            section = section.child(
                div()
                    .mt(px(8.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(reset)
                    .child(save),
            );
        }
        section.when_some(
            self.field_error(errors::Field::ResourceGuard),
            |section, message| section.child(controls::error(message)),
        )
    }
}

#[cfg(test)]
#[path = "resource_guard_tests.rs"]
mod tests;
