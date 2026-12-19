use super::{Field, NumberKind};
use gpui::{App, Context, Entity, TextAlign};

impl Field {
    pub(crate) fn folder_filter(cx: &mut App) -> Entity<Self> {
        let field = Self::settings_input(None, cx);
        field.update(cx, |field, _| {
            field.compact = true;
            field.font_size = 12.;
            field.line_height = 16.;
            field.placeholder = "Filter folder".into();
        });
        field
    }

    /// A small centered input for the color popup. Numeric kinds step with Up/Down.
    pub(crate) fn color_input(number_kind: Option<NumberKind>, cx: &mut App) -> Entity<Self> {
        let field = Self::settings_input(number_kind, cx);
        field.update(cx, |field, _| {
            field.compact = true;
            field.font_size = 11.;
            field.line_height = 12.;
            field.text_align = TextAlign::Center;
            field.max_utf16_units = Some(if number_kind.is_some() { 3 } else { 7 });
        });
        field
    }

    /// A textarea inline in a Settings page, so Tab reaches it.
    pub(crate) fn settings_textarea(text: String, cx: &mut App) -> Entity<Self> {
        let field = Self::textarea(text, cx);
        field.update(cx, |field, _| field.settings_input = true);
        field
    }

    pub(crate) fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.anchor = 0;
        self.set_cursor(self.text.len(), true);
        cx.notify();
    }
}
