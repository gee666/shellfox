use super::*;
use state::Draft;

fn custom() -> String {
    "memory:\n  kill_below_available: 3%\n".into()
}
fn guard_patch(guard: ResourceGuardSettings) -> SettingsPatch {
    SettingsPatch {
        resource_guard: Some(guard),
        ..Default::default()
    }
}

#[test]
fn the_switch_starts_off_and_toggling_keeps_the_config() {
    let guard = Settings::default().resource_guard;
    assert!(!guard.enabled);
    let on = toggled(&ResourceGuardSettings {
        enabled: false,
        config: Some(custom()),
    });
    assert!(on.enabled);
    assert_eq!(on.config.as_deref(), Some(custom().as_str()));
    let off = toggled(&on);
    assert!(!off.enabled);
    assert_eq!(off.config, on.config);
}

#[test]
fn save_rejects_invalid_yaml_with_its_line() {
    let error = settings_for(
        true,
        "check_interval_seconds: 5\nmemory:\n  warn_below: 10%\n",
    )
    .unwrap_err();
    assert!(error.starts_with("Line 3: "), "{error}");
}

#[test]
fn the_default_text_is_stored_as_none_and_custom_text_as_is() {
    let reset = settings_for(true, DEFAULT_RESOURCE_GUARD_YAML).unwrap();
    assert_eq!(reset.config, None);
    assert!(reset.enabled);
    assert_eq!(reset.yaml(), DEFAULT_RESOURCE_GUARD_YAML);
    let saved = settings_for(false, &custom()).unwrap();
    assert_eq!(saved.config, Some(custom()));
}

#[test]
fn refresh_follows_saved_yaml_but_keeps_unsaved_edits() {
    assert_eq!(follow("", "", "a: 1"), Some("a: 1".into()));
    assert_eq!(follow("a: 1", "a: 1", "a: 2"), Some("a: 2".into()));
    assert_eq!(follow("edited", "a: 1", "a: 2"), None);
    assert_eq!(follow("a: 2", "a: 2", "a: 2"), None);
}

#[test]
fn queued_edits_carry_the_resource_guard() {
    let mut draft = Draft::new(Settings::default()).unwrap();
    draft
        .stage(guard_patch(toggled(&draft.value.resource_guard)))
        .unwrap();
    draft
        .stage(SettingsPatch {
            auto_update: Some(false),
            ..Default::default()
        })
        .unwrap();
    let sent = draft.take_save().unwrap();
    assert_eq!(sent.auto_update, Some(false));
    assert!(sent.resource_guard.unwrap().enabled);
}

#[test]
fn an_older_save_reply_keeps_an_external_resource_guard_change() {
    let mut draft = Draft::new(Settings::default()).unwrap();
    draft
        .stage(SettingsPatch {
            auto_update: Some(false),
            ..Default::default()
        })
        .unwrap();
    let sent = draft.take_save().unwrap();
    let reply = draft.server.patched(sent).unwrap();
    let mut external = draft.server.clone();
    external.resource_guard = settings_for(true, &custom()).unwrap();
    draft.observed(external.clone()).unwrap();
    draft.saved(reply).unwrap();
    assert_eq!(draft.value.resource_guard, external.resource_guard);
}

#[test]
fn a_saved_config_survives_reload() {
    let mut draft = Draft::new(Settings::default()).unwrap();
    let guard = settings_for(true, &custom()).unwrap();
    draft.stage(guard_patch(guard.clone())).unwrap();
    let sent = draft.take_save().unwrap();
    let stored = draft.server.patched(sent).unwrap();
    draft.saved(stored.clone()).unwrap();
    let json = serde_json::to_string(&stored).unwrap();
    let reloaded: Settings = serde_json::from_str(&json).unwrap();
    let draft = Draft::new(reloaded).unwrap();
    assert_eq!(draft.value.resource_guard, guard);
    assert_eq!(draft.value.resource_guard.yaml(), custom());
}
