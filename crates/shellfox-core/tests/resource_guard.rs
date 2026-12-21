use serde_json::json;
use shellfox_core::*;

fn error(yaml: &str) -> GuardConfigError {
    ResourceGuardConfig::parse(yaml).unwrap_err()
}

#[test]
fn shipped_yaml_parses_to_the_built_in_defaults() {
    let parsed = ResourceGuardConfig::parse(DEFAULT_RESOURCE_GUARD_YAML).unwrap();
    assert_eq!(parsed, ResourceGuardConfig::default());
    assert_eq!(parsed.check_interval_seconds, 5);
    assert_eq!(parsed.kill.unknown, UnknownProcesses::First);
    assert!(parsed.disk.paths.auto && parsed.disk.paths.paths.is_empty());
    assert!(parsed.containers.enabled && parsed.wsl.enabled);
    assert_eq!(parsed.kill.growth_window_seconds, 120);
    assert_eq!(parsed.kill.never, ["sshd", "shellfox"]);
    assert_eq!(
        parsed.kill.later.last().map(String::as_str),
        Some("redis-server")
    );
    assert_eq!(ResourceGuardConfig::parse("").unwrap(), parsed);
}

#[test]
fn omitted_fields_keep_their_defaults() {
    let parsed = ResourceGuardConfig::parse("memory:\n  kill_below_available: 1%\n").unwrap();
    assert_eq!(parsed.memory.kill_below_available, Threshold::Percent(1.0));
    assert_eq!(
        parsed.memory.warn_below_available,
        ResourceGuardConfig::default().memory.warn_below_available
    );
    assert_eq!(parsed.kill, ResourceGuardConfig::default().kill);
}

#[test]
fn configs_saved_with_the_retired_repeat_setting_still_load() {
    let parsed =
        ResourceGuardConfig::parse("messages:\n  repeat_after_minutes: 10\n  prefix: \"[g]\"\n")
            .unwrap();
    assert_eq!(parsed.messages.prefix, "[g]");
}

#[test]
fn syntax_and_unknown_field_errors_name_the_line() {
    let typo = error("check_interval_seconds: 5\nmemory:\n  warn_below: 10%\n");
    assert_eq!(typo.line, Some(3));
    assert!(typo.message.contains("warn_below"), "{typo}");
    let bad = error("disk:\n  warn_below_free: lots\n");
    assert_eq!(bad.line, Some(2));
    assert!(bad.message.contains("lots"), "{bad}");
    assert!(error("memory: [1,\n").line.is_some());
}

#[test]
fn semantic_errors_name_the_field_and_its_line() {
    let inverted = error("memory:\n  warn_below_available: 15%\n  kill_below_available: 30%\n");
    assert_eq!(inverted.line, Some(3));
    assert!(
        inverted.message.starts_with("memory.kill_below_available:"),
        "{inverted}"
    );
    let clear = error("disk:\n  clear_above_free: 5GB\n");
    assert!(
        clear.message.starts_with("disk.warn_below_free:"),
        "{clear}"
    );
    let placeholder = error("messages:\n  warn: \"{nope} is low\"\n");
    assert_eq!(placeholder.line, Some(2));
    assert!(placeholder.message.contains("{nope}"), "{placeholder}");
    for yaml in [
        "check_interval_seconds: 0",
        "kill:\n  wait_after_kill_seconds: 0",
        "kill:\n  growth_window_seconds: 5",
        "containers:\n  enabled: maybe",
        "kill:\n  unknown: sometimes",
        "kill:\n  first: [\"\"]",
        "messages:\n  clear: \"\"",
        "disk:\n  paths: 3",
    ] {
        assert!(ResourceGuardConfig::parse(yaml).is_err(), "{yaml}");
    }
    let huge = "#".repeat(MAX_RESOURCE_GUARD_YAML + 1);
    assert!(ResourceGuardConfig::parse(&huge).is_err());
}

#[test]
fn the_stricter_of_percent_and_size_wins_and_bands_stay_ordered() {
    let memory = ResourceGuardConfig::default().memory;
    let gb = 1u64 << 30;
    // 64 GB: 5% (3.2 GB) is stricter than the 2 GB floor.
    let large = memory.bands(64 * gb);
    assert_eq!(large.critical, (64 * gb) / 20);
    assert_eq!(large.warn, ((64 * gb) as f64 * 0.15) as u64);
    // 8 GB: the 2 GB floor is stricter than 5% and lifts warn and clear with it.
    let small = memory.bands(8 * gb);
    assert_eq!(small.critical, 2 * gb);
    assert_eq!(small.warn, 2 * gb);
    assert!(small.clear >= small.warn);
    // Disk bands are sizes: a terabyte disk with 100 GB free is fine.
    for total in [100 * gb, 1024 * gb] {
        let disk = ResourceGuardConfig::default().disk.bands(total);
        assert_eq!(
            (disk.critical, disk.warn, disk.clear),
            (2 * gb, 10 * gb, 20 * gb)
        );
    }
}

#[test]
fn paths_accept_auto_a_list_or_both() {
    let parsed = ResourceGuardConfig::parse("disk:\n  paths: [auto, /data]\n").unwrap();
    assert!(parsed.disk.paths.auto);
    assert_eq!(parsed.disk.paths.paths, ["/data"]);
    let only = ResourceGuardConfig::parse("disk:\n  paths:\n    - D:\\\\\n").unwrap();
    assert!(!only.disk.paths.auto);
}

#[test]
fn messages_render_on_one_line_with_the_prefix() {
    let messages = ResourceGuardConfig::default().messages;
    let body = GuardMessages::fill(
        &messages.warn,
        &[
            ("resource", "Memory".into()),
            ("used_pct", "91".into()),
            ("free", format_size(3 << 29)),
        ],
    );
    let text = messages.line(&[body, "Next.".into()]);
    assert!(text.starts_with("[shellfox resource guard] Memory is at 91% (1.5 GB free)."));
    assert!(text.ends_with(" Next."));
    assert!(!text.contains(['\n', '\r']));
}

#[test]
fn settings_store_the_guard_off_by_default_and_validate_its_yaml() {
    let settings = Settings::default();
    assert!(!settings.resource_guard.enabled);
    assert!(serde_json::to_value(&settings)
        .unwrap()
        .get("resourceGuard")
        .is_none());
    // A settings file from before the guard reads with it off.
    let mut old = serde_json::to_value(&settings).unwrap();
    old.as_object_mut().unwrap().remove("resourceGuard");
    let upgraded: Settings = serde_json::from_value(old).unwrap();
    assert!(!upgraded.resource_guard.enabled);
    assert_eq!(upgraded.resource_guard.yaml(), DEFAULT_RESOURCE_GUARD_YAML);

    let on = settings
        .patched(serde_json::from_value(json!({"resourceGuard": {"enabled": true}})).unwrap())
        .unwrap();
    assert!(on.resource_guard.enabled);
    let value = serde_json::to_value(&on).unwrap();
    assert_eq!(value["resourceGuard"], json!({"enabled": true}));
    assert!(on
        .beta_compatible_json()
        .unwrap()
        .get("resourceGuard")
        .is_none());

    let invalid: SettingsPatch = serde_json::from_value(
        json!({"resourceGuard": {"enabled": true, "config": "check_interval_seconds: 0"}}),
    )
    .unwrap();
    let message = settings.patched(invalid).unwrap_err().message;
    assert!(
        message.starts_with("Resource guard config: Line 1:"),
        "{message}"
    );
    assert!(serde_json::from_value::<SettingsPatch>(json!({"resourceGuard": null})).is_err());
}
