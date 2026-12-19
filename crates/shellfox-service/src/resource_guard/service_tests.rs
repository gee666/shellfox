use crate::Service;
use shellfox_core::{ResourceGuardSettings, SettingsPatch};
use std::time::{Duration, Instant};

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

#[test]
fn a_config_change_restarts_the_worker_with_it() {
    let (_data, mut service) = open();
    set(&service, true, None);
    pump(&mut service);
    assert_eq!(service.guard.messages.prefix, "[shellfox resource guard]");
    set(&service, true, Some("messages:\n  prefix: \"[guard]\"\n"));
    pump(&mut service);
    assert_eq!(service.guard.messages.prefix, "[guard]");
    assert!(service.guard.worker.is_some());
}
