use super::{controls::Action, *};

/// The `uploadDeleteHours` choices; 0 keeps uploads.
pub(super) const CHOICES: [(u32, &str); 5] = [
    (1, "1 hour"),
    (24, "1 day"),
    (168, "7 days"),
    (720, "30 days"),
    (0, "Never"),
];

impl SettingsPanel {
    pub(super) fn upload_retention(&mut self, hours: u32, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.palette;
        let mut row = div().flex().flex_wrap().gap(px(6.));
        for (choice, label) in CHOICES {
            let selected = choice == hours;
            row = row.child(
                self.button(
                    format!("upload-retention-{choice}"),
                    label,
                    Action::UploadRetention(choice),
                    cx,
                )
                .pressed(selected)
                .when(selected, |style| {
                    style.border_color(p.accent).text_color(p.accent)
                }),
            );
        }
        controls::section(p)
            .child(controls::heading("Delete terminal uploads after"))
            .child(row)
            .when_some(
                self.field_error(errors::Field::Uploads),
                |section, message| section.child(controls::error(message)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use state::Draft;

    #[test]
    fn every_choice_is_a_valid_setting_and_saves_only_its_field() {
        let defaults = Settings::default();
        assert!(
            CHOICES
                .iter()
                .any(|(hours, _)| *hours == defaults.upload_delete_hours)
        );
        for (hours, _) in CHOICES {
            let mut draft = Draft::new(defaults.clone()).unwrap();
            let patch = SettingsPatch {
                upload_delete_hours: Some(hours),
                ..Default::default()
            };
            assert_eq!(
                draft.stage(patch.clone()).unwrap(),
                hours != defaults.upload_delete_hours
            );
            if hours != defaults.upload_delete_hours {
                assert_eq!(draft.take_save(), Some(patch));
                assert_eq!(draft.value.upload_delete_hours, hours);
            }
        }
    }
}
