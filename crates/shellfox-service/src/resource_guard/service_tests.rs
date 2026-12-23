use super::*;
use shellfox_core::SettingsPatch;

fn open() -> (tempfile::TempDir, Service) {
    let data = crate::tests::scratch();
    let service = Service::open_owned(data.path(), &std::env::current_exe().unwrap()).unwrap();
    (data, service)
}
fn set(service: &Service, enabled: bool, config: Option<&str>) {
    service
        .host
        .save_global_settings(SettingsPatch {
            resource_guard: Some(ResourceGuardSettings {
                enabled,
                config: config.map(str::to_owned),
            }),
            ..Default::default()
        })
        .unwrap();
}
/// Pumps as the owner does, past the settings refresh interval.
fn pump(service: &mut Service) {
    service.guard.next_refresh = None;
    service.pump_resource_guard();
}

#[test]
fn a_fresh_store_has_the_guard_off_and_starts_no_thread() {
    let (_data, mut service) = open();
    assert!(
        !service
            .host
            .global_settings()
            .unwrap()
            .resource_guard
            .enabled
    );
    pump(&mut service);
    assert!(service.guard.worker.is_none());
    assert_eq!(service.resource_guard_status(), Default::default());
}

#[test]
fn turning_it_on_checks_and_turning_it_off_stops() {
    let (_data, mut service) = open();
    set(&service, true, Some("check_interval_seconds: 1\n"));
    pump(&mut service);
    assert!(service.guard.worker.is_some());
    let deadline = Instant::now() + Duration::from_secs(30);
    while service.resource_guard_status().resources.is_empty() {
        assert!(Instant::now() < deadline, "no check reported");
        std::thread::sleep(Duration::from_millis(50));
        service.pump_resource_guard();
    }
    let status = service.resource_guard_status();
    assert!(status.enabled);
    assert_eq!(status.resources[0].label, "Memory");
    assert!(status
        .resources
        .iter()
        .any(|r| r.label.starts_with("Disk ")));
    set(&service, false, None);
    pump(&mut service);
    assert!(service.guard.worker.is_none());
    assert!(!service.resource_guard_status().enabled);
}

/// Pumps until the guard reports, then returns memory's level.
fn memory_level(service: &mut Service, wanted: impl Fn(Level) -> bool) -> Level {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        service.pump_resource_guard();
        let status = service.resource_guard_status();
        match status.resources.first() {
            Some(memory) if wanted(memory.level) => return memory.level,
            _ => assert!(Instant::now() < deadline, "no such check: {status:?}"),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_config_change_applies_to_the_running_guard_at_once() {
    let (_data, mut service) = open();
    // Checks an hour apart: only the change itself can bring the second one.
    let config = |prefix: &str, warn: &str| {
        format!(
            "check_interval_seconds: 3600\nmemory:\n  warn_below_available: {warn}\n  \
             kill_below_available: 0.001%\n  min_available: 1KB\n  clear_above_available: 99.99%\n\
             kill:\n  enabled: false\nmessages:\n  prefix: \"{prefix}\"\n"
        )
    };
    set(&service, true, Some(&config("[old]", "0.002%")));
    pump(&mut service);
    memory_level(&mut service, |_| true);
    set(&service, true, Some(&config("[new]", "99.98%")));
    pump(&mut service);
    assert_eq!(service.guard.messages.prefix, "[new]");
    memory_level(&mut service, |level| level == Level::Warn);
    let log = service.resource_guard_status().log;
    assert!(log
        .iter()
        .any(|l| l.text == "Applied the changed settings."));
}

#[test]
fn a_waiting_message_is_typed_in_the_current_wording() {
    let notice = Notice {
        tab: TabId::new(),
        resource: model::Resource::Memory {
            machine: model::Machine::Host,
        },
        kind: policy::NoticeKind::Warn,
        values: vec![("free", "1 GB".into())],
    };
    let mut messages = GuardMessages::default();
    messages.prefix = "[guard]".into();
    messages.warn = "Wait ({free}).".into();
    let waiting = [notice];
    assert_eq!(line(&messages, &waiting), "[guard] Wait (1 GB).");
    messages.warn = "Clean up ({free}).".into();
    assert_eq!(line(&messages, &waiting), "[guard] Clean up (1 GB).");
}
