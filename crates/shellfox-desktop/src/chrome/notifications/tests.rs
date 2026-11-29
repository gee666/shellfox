use super::store::{ERROR_LIFETIME, INFO_LIFETIME, Notifications};
use super::*;
use std::time::Duration;

fn error(message: &str) -> Spec {
    Spec::message(Level::Error, None, None, message.into())
}

fn ids(store: &Notifications) -> Vec<u64> {
    store.notices().iter().map(|notice| notice.id).collect()
}

#[derive(Default)]
struct FakeClipboard(Vec<String>);
impl store::Clipboard for FakeClipboard {
    fn write_text(&mut self, text: String) {
        self.0.push(text);
    }
}

#[test]
fn machine_notices_keep_only_the_first_line_and_at_most_200_utf16_units() {
    assert_eq!(
        machine_notice_line("Cannot refresh this peer.\r\nTransport details"),
        "Cannot refresh this peer."
    );
    let multibyte = format!("{}🦊two", "x".repeat(199));
    assert_eq!(machine_notice_line(&multibyte), "x".repeat(199));
    assert_eq!(machine_notice_line(&"x".repeat(205)).len(), 200);
}

#[test]
fn source_key_and_error_code_keep_distinct_errors_with_the_same_message() {
    let now = Instant::now();
    let mut store = Notifications::default();
    let keyed = |key: Option<&str>, code: &str| {
        Spec::message(
            Level::Error,
            key.map(str::to_owned),
            Some(code.into()),
            "Failed".into(),
        )
    };
    assert!(matches!(
        store.push(keyed(None, "VALIDATION"), now),
        Pushed::New(_)
    ));
    assert!(matches!(
        store.push(keyed(None, "INTERNAL"), now),
        Pushed::New(_)
    ));
    assert!(matches!(
        store.push(keyed(Some("initial"), "INTERNAL"), now),
        Pushed::New(_)
    ));
    assert!(matches!(
        store.push(keyed(None, "INTERNAL"), now),
        Pushed::Merged(_)
    ));
    assert_eq!(store.notices().len(), 3);
}

#[test]
fn repeats_merge_into_one_notice_with_a_count_and_a_fresh_timer() {
    let now = Instant::now();
    let mut store = Notifications::default();
    let Pushed::New(id) = store.push(error("Failed"), now) else {
        panic!("first push shows");
    };
    let later = now + Duration::from_secs(4);
    assert_eq!(store.push(error("Failed"), later), Pushed::Merged(id));
    assert_eq!(store.notices().len(), 1);
    assert_eq!(store.notices()[0].count, 2);
    assert_eq!(store.next_deadline(), Some(later + ERROR_LIFETIME));
    assert!(!store.expire(now + ERROR_LIFETIME));
}

#[test]
fn closed_errors_stay_closed_until_their_original_expiration() {
    let now = Instant::now();
    let mut store = Notifications::default();
    let Pushed::New(id) = store.push(error("Failed"), now) else {
        panic!("first push shows");
    };
    assert!(store.close(id, now));
    assert!(store.notices().is_empty());
    let soon = now + Duration::from_secs(1);
    assert_eq!(store.push(error("Failed"), soon), Pushed::Suppressed);
    assert!(matches!(
        store.push(error("Failed"), now + ERROR_LIFETIME),
        Pushed::New(_)
    ));
}

#[test]
fn timed_notices_expire_after_their_lifetime() {
    let now = Instant::now();
    let mut store = Notifications::default();
    store.push(
        Spec::message(Level::Info, None, None, "Path copied".into()),
        now,
    );
    store.push(error("Failed"), now);
    assert!(store.expire(now + INFO_LIFETIME));
    assert_eq!(store.notices()[0].message, "Failed");
    assert!(store.expire(now + ERROR_LIFETIME));
    assert!(store.notices().is_empty());
}

#[test]
fn hover_pauses_the_countdown_and_leave_resumes_it() {
    let now = Instant::now();
    let mut store = Notifications::default();
    let Pushed::New(id) = store.push(error("Failed"), now) else {
        panic!("first push shows");
    };
    let entered = now + Duration::from_secs(2);
    assert!(store.hover(id, true, entered));
    assert_eq!(store.next_deadline(), None);
    assert!(!store.expire(now + Duration::from_secs(60)));
    let left = now + Duration::from_secs(60);
    assert!(store.hover(id, false, left));
    let resumed = left + (ERROR_LIFETIME - Duration::from_secs(2));
    assert_eq!(store.next_deadline(), Some(resumed));
    assert!(!store.expire(resumed - Duration::from_millis(1)));
    assert!(store.expire(resumed));
}

#[test]
fn close_removes_the_notice() {
    let now = Instant::now();
    let mut store = Notifications::default();
    store.push(error("one"), now);
    let Pushed::New(two) = store.push(error("two"), now) else {
        panic!("second push shows");
    };
    assert!(store.close(two, now));
    assert!(!store.close(two, now));
    assert_eq!(store.notices().len(), 1);
}

#[test]
fn copy_writes_the_whole_message_with_details() {
    let now = Instant::now();
    let mut store = Notifications::default();
    let spec = error("Cannot refresh this peer.")
        .details(Some("Cannot refresh this peer.\nTransport details".into()));
    let Pushed::New(id) = store.push(spec, now) else {
        panic!("first push shows");
    };
    let mut clipboard = FakeClipboard::default();
    assert!(store.copy(id, &mut clipboard));
    assert!(!store.copy(id + 1, &mut clipboard));
    assert_eq!(
        clipboard.0,
        ["Cannot refresh this peer.\n\nCannot refresh this peer.\nTransport details"]
    );
}

#[test]
fn only_timed_notices_are_pushed_out_beyond_four() {
    let now = Instant::now();
    let mut store = Notifications::default();
    store.sticky("Upload failed".into());
    for id in 1..=6 {
        store.push(error(&id.to_string()), now);
    }
    let messages: Vec<_> = store.notices().iter().map(|n| n.message.as_str()).collect();
    assert_eq!(messages, ["Upload failed", "3", "4", "5", "6"]);
}

#[test]
fn sticky_notices_never_expire_and_stay_until_closed() {
    let now = Instant::now();
    let mut store = Notifications::default();
    store.sticky("Upload failed".into());
    store.sticky("Upload failed".into());
    assert_eq!(store.notices().len(), 1);
    assert_eq!(store.notices()[0].count, 2);
    assert_eq!(store.next_deadline(), None);
    assert!(!store.expire(now + Duration::from_secs(3600)));
    let id = store.notices()[0].id;
    assert!(store.close(id, now));
    assert!(store.notices().is_empty());
}

#[test]
fn a_held_condition_shows_once_and_clears_when_it_resolves() {
    let mut store = Notifications::default();
    assert!(store.hold(Condition::HostStall, "Waiting".into(), None));
    assert!(!store.hold(Condition::HostStall, "Waiting".into(), None));
    assert_eq!(store.notices().len(), 1);
    assert_eq!(store.notices()[0].count, 1);
    assert!(store.release(&Condition::HostStall));
    assert!(store.notices().is_empty());
}

#[test]
fn a_held_condition_closed_by_hand_returns_only_after_it_resolved() {
    let now = Instant::now();
    let mut store = Notifications::default();
    store.hold(Condition::Update, "Rolled back".into(), None);
    let id = ids(&store)[0];
    store.close(id, now);
    assert!(!store.hold(Condition::Update, "Rolled back".into(), None));
    store.release(&Condition::Update);
    assert!(store.hold(Condition::Update, "Rolled back".into(), None));
}

#[test]
fn a_raised_condition_merges_and_shows_again_after_close() {
    let now = Instant::now();
    let mut store = Notifications::default();
    store.raise(Condition::FileSave, "Save failed".into());
    store.raise(Condition::FileSave, "Save failed again".into());
    assert_eq!(store.notices().len(), 1);
    assert_eq!(store.notices()[0].message, "Save failed again");
    store.close(ids(&store)[0], now);
    store.raise(Condition::FileSave, "Save failed".into());
    assert_eq!(store.notices().len(), 1);
    store.outcome(Condition::FileSave, None);
    assert!(store.notices().is_empty());
}

#[test]
fn refused_peers_hold_a_notice_until_they_accept() {
    let mut store = Notifications::default();
    let refused = |peers: &[&str]| {
        peers
            .iter()
            .map(|peer| (peer.to_string(), format!("{peer}: denied")))
            .collect()
    };
    assert!(store.hold_peers(refused(&["alpha", "beta"])));
    assert!(!store.hold_peers(refused(&["alpha", "beta"])));
    assert!(store.hold_peers(refused(&["beta"])));
    let messages: Vec<_> = store.notices().iter().map(|n| n.message.as_str()).collect();
    assert_eq!(messages, ["beta: denied"]);
}

#[test]
fn a_restart_ask_becomes_its_confirmation() {
    let mut store = Notifications::default();
    store.hold(
        Condition::HostStall,
        "Waiting".into(),
        Some(Action::AskRestartHost),
    );
    let id = ids(&store)[0];
    assert!(store.revise(
        id,
        "Restarting ends every terminal.",
        Some(Action::RestartHost)
    ));
    let notice = store.notice(id).unwrap();
    assert_eq!(notice.action, Some(Action::RestartHost));
    assert_eq!(notice.level, Level::Sticky);
}

#[test]
fn access_notices_track_new_peer_ids_not_repeated_snapshots() {
    let mut notifications = Notifications::default();
    assert_eq!(
        notifications
            .update_access([("alpha", "Workstation")])
            .as_deref(),
        Some("Workstation wants to connect")
    );
    assert_eq!(
        notifications.update_access([("alpha", "Workstation")]),
        None
    );
    assert_eq!(
        notifications
            .update_access([
                ("alpha", "Workstation"),
                ("beta", "Phone"),
                ("gamma", "Tablet")
            ])
            .as_deref(),
        Some("2 devices want to connect")
    );
    assert_eq!(notifications.update_access([]), None);
    assert_eq!(
        notifications.update_access([("beta", "Phone")]).as_deref(),
        Some("Phone wants to connect")
    );
    assert_eq!(ACCESS_LIFETIME, Duration::from_secs(12));
}

#[test]
fn an_operation_failure_shows_the_host_message_and_copies_the_chain() {
    let host = shellfox_core::Error::new(shellfox_core::ErrorCode::Validation, "Bad size");
    let error = anyhow::Error::new(host).context("Settings save");
    assert_eq!(
        operation_message(&error),
        (Some("VALIDATION".into()), "Bad size".into())
    );
    let other = anyhow::anyhow!("socket closed").context("Settings save");
    assert_eq!(
        operation_message(&other).1,
        "Host operation failed: Settings save: socket closed"
    );

    let mut store = Notifications::default();
    store.raise_detailed(
        Condition::Settings,
        "Settings were not saved: Bad size".into(),
        Some("Settings save: Bad size".into()),
    );
    let mut clipboard = FakeClipboard::default();
    store.copy(ids(&store)[0], &mut clipboard);
    assert_eq!(
        clipboard.0,
        ["Settings were not saved: Bad size\n\nSettings save: Bad size"]
    );
}

#[test]
fn cancelling_a_restart_returns_to_the_ask() {
    let mut store = Notifications::default();
    let ask = Some(Action::AskRestartHost);
    store.hold(Condition::HostStall, "Waiting".into(), ask);
    let id = ids(&store)[0];
    store.revise(
        id,
        "Restarting ends every terminal.",
        Some(Action::RestartHost),
    );
    store.revise(id, "Waiting", ask);
    let notice = store.notice(id).unwrap();
    assert_eq!((notice.message.as_str(), notice.action), ("Waiting", ask));
}
