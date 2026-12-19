use super::mutation_order::{reattach, resize, write, written};
use super::*;

fn refuse_resize(h: &mut Harness, request: &NativeRequest, code: &str) {
    let reply = json!({"ok":false,"error":{"code":code,"message":"refused","retryable":false}});
    assert_eq!(h.complete(request, reply.to_string().as_bytes()), 0);
}
#[test]
fn a_refused_resize_keeps_typing_and_is_never_sent_again() {
    let mut h = Harness::new();
    h.connect();
    let view = NativeView::attach(&mut h);
    assert_eq!(resize(&h, &view).0, 0);
    let first = h.request();
    refuse_resize(&mut h, &first, "NATIVE_UNAVAILABLE");
    assert!(h.event().get("reattach").is_none());
    assert_eq!(write(&h, &view, b"typed").0, 0);
    let typed = h.request();
    assert_eq!(typed.body["payload"]["data"], "typed");
    written(&h, &typed);
    thread::sleep(Duration::from_millis(1500));
    h.dispatch();
    assert!(
        h.mock.requests.is_empty(),
        "the refused size was sent again"
    );
    // The next layout change sends its size.
    let mut operation = 0;
    assert_eq!(
        unsafe { sfm_client_terminal_resize(h.handle, view.0, 100, 40, &mut operation) },
        0
    );
    assert_eq!(h.request().body["payload"]["rows"], 40);
}
#[test]
fn a_host_that_always_loses_resizes_reattaches_only_once() {
    let mut h = Harness::new();
    h.connect();
    let view = NativeView::attach(&mut h);
    assert_eq!(resize(&h, &view).0, 0);
    let first = h.request();
    refuse_resize(&mut h, &first, "TARGET_LOST");
    assert_eq!(h.event()["reattach"][0]["tabId"], TAB);
    reattach(&mut h, &view);
    assert_eq!(resize(&h, &view).0, 0);
    let again = h.request();
    refuse_resize(&mut h, &again, "TARGET_LOST");
    let event = h.event();
    assert!(event.get("reattach").is_none(), "no reattach loop: {event}");
    assert_eq!(write(&h, &view, b"still typing").0, 0);
    assert_eq!(h.request().body["payload"]["data"], "still typing");
}
#[test]
fn a_refused_size_goes_once_more_when_the_host_next_sends_output() {
    let mut h = Harness::new();
    h.connect();
    let view = NativeView::attach(&mut h);
    assert_eq!(resize(&h, &view).0, 0);
    let first = h.request();
    refuse_resize(&mut h, &first, "NATIVE_UNAVAILABLE");
    h.event();
    // Output from the terminal shows it running: the refused size goes once.
    let output =
        include_bytes!("../../shellfox-client/tests/fixtures/terminal-events-success.json");
    poll(&mut h, output);
    let again = h.request();
    assert_eq!(again.body["method"], "resizeTerminal");
    assert_eq!(again.body["payload"]["rows"], 30);
    refuse_resize(&mut h, &again, "NATIVE_UNAVAILABLE");
    // Refused again, it waits for the next output, never for a timer.
    thread::sleep(Duration::from_millis(1500));
    h.dispatch();
    assert!(h.mock.requests.is_empty(), "sent without a host event");
}
#[test]
fn a_newer_size_replaces_a_refused_one() {
    let mut h = Harness::new();
    h.connect();
    let view = NativeView::attach(&mut h);
    assert_eq!(resize(&h, &view).0, 0);
    let first = h.request();
    refuse_resize(&mut h, &first, "NATIVE_UNAVAILABLE");
    let mut operation = 0;
    assert_eq!(
        unsafe { sfm_client_terminal_resize(h.handle, view.0, 100, 40, &mut operation) },
        0
    );
    let newer = h.request();
    assert_eq!(newer.body["payload"]["rows"], 40);
    assert_eq!(
        h.complete(&newer, br#"{"ok":true,"value":{"resized":true}}"#),
        0
    );
    let output =
        include_bytes!("../../shellfox-client/tests/fixtures/terminal-events-success.json");
    poll(&mut h, output);
    thread::sleep(Duration::from_millis(100));
    h.dispatch();
    assert!(
        h.mock.requests.is_empty(),
        "the old size came back: {:?}",
        h.mock.requests
    );
}
/// Answers one native poll with `response`.
fn poll(h: &mut Harness, response: &[u8]) {
    let mut operation = 0;
    assert_eq!(unsafe { sfm_client_poll(h.handle, &mut operation) }, 0);
    let request = h.request();
    assert_eq!(request.path, "/v1/events");
    assert_eq!(h.complete(&request, response), 0);
}
#[test]
fn a_resize_that_never_left_the_phone_keeps_the_connection_and_typing() {
    let mut h = Harness::new();
    h.connect();
    let view = NativeView::attach(&mut h);
    assert_eq!(resize(&h, &view).0, 0);
    let first = h.request();
    assert_eq!(h.fail(&first, 7), 0);
    let event = h.event();
    assert_eq!(event["connection"]["status"], "connected", "{event}");
    assert!(event.get("reattach").is_none(), "{event}");
    assert!(event["connection"].get("failure").is_none(), "{event}");
    assert_eq!(write(&h, &view, b"typed").0, 0);
    assert_eq!(h.request().body["payload"]["data"], "typed");
}
#[test]
fn a_resize_lost_after_sending_still_retires_the_connection() {
    let mut h = Harness::new();
    h.connect();
    let view = NativeView::attach(&mut h);
    assert_eq!(resize(&h, &view).0, 0);
    let first = h.request();
    assert_eq!(h.fail(&first, 3), 0);
    let event = h.event();
    assert_eq!(event["connection"]["status"], "reconnecting", "{event}");
    assert_eq!(
        event["connection"]["failure"],
        json!({"method":"resizeTerminal","cause":"unavailable"})
    );
}
