use super::*;
use std::sync::mpsc;

fn admitted(value: Value, attempts: usize) -> usize {
    let mut h = Harness::new();
    h.connect();
    let mut accepted = 0;
    for _ in 0..attempts {
        let (status, operation) = h.operation(value.clone());
        if status == 0 {
            accepted += 1;
        } else {
            assert_eq!(status, BUSY);
            assert_eq!(operation, 0);
        }
    }
    h.close();
    accepted
}
#[test]
fn operation_admission_reserves_result_space_per_method_before_native_go_runs() {
    // File contents reserve a full 8 MiB response: three fit the 32 MiB budget.
    let read = json!({"method":"readFile","payload":{"path":"/work/notes.txt"}});
    assert_eq!(admitted(read, 20), 3);
    // Small results reserve their own bound, so only the live-operation cap applies.
    let home = json!({"method":"getHomeDirectory","payload":{}});
    assert_eq!(admitted(home, 200), 128);
    // Catalog-sized replies may outgrow their 1 MiB tier: three at a time.
    let snapshot = json!({"method":"getSnapshot","payload":{}});
    assert_eq!(admitted(snapshot, 20), 3);
}
/// A valid snapshot of `sessions` sessions, each with long working directories.
fn large_snapshot(sessions: usize) -> Vec<u8> {
    let mut reply: Value = serde_json::from_slice(include_bytes!(
        "../../shellfox-client/tests/fixtures/manager-snapshot-success.json"
    ))
    .unwrap();
    let template = reply["value"]["sessions"][0].clone();
    let cwd = format!("C:\\{}", "a".repeat(30000));
    let list: Vec<Value> = (0..sessions)
        .map(|index| {
            let mut session = template.clone();
            let id = format!("00000000-0000-4000-8000-{index:012}");
            session["id"] = id.clone().into();
            session["cwd"] = cwd.clone().into();
            let tab = &mut session["tabs"][0];
            tab["id"] = format!("00000000-0000-4000-9000-{index:012}").into();
            tab["generation"] = format!("00000000-0000-4000-a000-{index:012}").into();
            tab["sessionId"] = id.into();
            tab["cwd"] = cwd.clone().into();
            session["tabs"] = json!([tab.clone()]);
            session
        })
        .collect();
    reply["value"]["sessions"] = list.into();
    serde_json::to_vec(&reply).unwrap()
}
/// Reads a loaded snapshot's completion and returns its operation ID.
fn snapshot_event(h: &mut Harness, sessions: usize) -> String {
    let event = h.event();
    assert_eq!(event["status"], 0);
    assert_eq!(event["result"]["ok"], true);
    let list = event["result"]["value"]["sessions"].as_array().unwrap();
    assert_eq!(list.len(), sessions);
    event["operationId"].as_str().unwrap().to_owned()
}
#[test]
fn a_snapshot_larger_than_its_tier_loads_with_one_host_call() {
    let mut h = Harness::new();
    h.connect();
    let snapshot = large_snapshot(40);
    assert!(snapshot.len() > 2 * 1024 * 1024);
    let (status, operation) = h.operation(json!({"method":"getSnapshot","payload":{}}));
    assert_eq!(status, 0);
    let request = h.request();
    assert_eq!(request.body["method"], "getSnapshot");
    assert_eq!(h.complete(&request, &snapshot), 0);
    assert_eq!(snapshot_event(&mut h, 40), operation.to_string());
    thread::sleep(Duration::from_millis(50));
    h.dispatch();
    assert!(h.mock.requests.is_empty(), "the snapshot was sent again");
    h.close();
}
#[test]
fn results_over_the_budget_hold_admission_until_they_are_read() {
    unsafe extern "C" fn wake(context: *mut c_void, _: u64) {
        let woken = unsafe { &*context.cast::<mpsc::Sender<()>>() };
        let _ = woken.send(());
    }
    // Declared before the harness so it outlives the waker that close clears.
    let (woken, wakes) = mpsc::channel::<()>();
    let mut h = Harness::new();
    h.connect();
    let context = ptr::from_ref(&woken).cast_mut().cast();
    assert_eq!(
        unsafe { sfm_client_set_waker(h.handle, Some(wake), context) },
        0
    );
    // Two full reads stay in flight; three snapshots each deliver ~7.5 MB.
    let read = json!({"method":"readFile","payload":{"path":"/work/notes.txt"}});
    let snapshot = json!({"method":"getSnapshot","payload":{}});
    for value in [&read, &read] {
        assert_eq!(h.operation(value.clone()).0, 0);
    }
    let mut snapshots: Vec<String> = (0..3)
        .map(|_| h.operation(snapshot.clone()).1.to_string())
        .collect();
    let mut requests: Vec<_> = (0..5).map(|_| h.request()).collect();
    requests.retain(|request| request.body["method"] == "getSnapshot");
    assert_eq!(requests.len(), 3);
    let large = large_snapshot(125);
    assert!(large.len() > 7 * 1024 * 1024 && large.len() < 8 * 1024 * 1024);
    for request in &requests {
        assert_eq!(h.complete(request, &large), 0);
    }
    // Decoding three 7.5 MB results takes seconds on slow runners, so wait for
    // the client's own wake rather than a deadline. Dispatch re-arms the waker
    // before the count is checked, so no queued result can be missed. The
    // deadline only turns a lost result into a failure instead of a hang.
    let mobile = registry_lookup(h.handle).unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        h.dispatch();
        if mobile.state.lock().unwrap().events.len() == 3 {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            wakes.recv_timeout(left).is_ok(),
            "hang guard: the three snapshot results were not queued within 120 s"
        );
    }
    {
        let s = mobile.state.lock().unwrap();
        let held = s.event_bytes + s.reserved_bytes;
        assert!(held > super::super::reservations::EVENT_BUDGET);
        assert!(held <= super::super::reservations::MEMORY_BOUND);
    }
    let home = json!({"method":"getHomeDirectory","payload":{}});
    assert_eq!(h.operation(home.clone()), (BUSY, 0));
    let mut loaded: Vec<String> = (0..3).map(|_| snapshot_event(&mut h, 125)).collect();
    loaded.sort();
    snapshots.sort();
    assert_eq!(loaded, snapshots);
    assert_eq!(h.operation(home).0, 0);
    h.close();
}
