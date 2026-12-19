//! The resource guard's kill: only a verified member of the tab's Job, never
//! its shell, a stale birth or a process outside the Job.
#![cfg(all(windows, feature = "test-support"))]
#[path = "support/pty.rs"]
#[allow(dead_code)]
mod support;
use shellfox_terminal::inspection::RawProcessIdentity;
use shellfox_terminal::{PtyOutput, PtySession};
use std::time::{Duration, Instant};
use support::Scratch;

fn until(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "observation timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The FILETIME creation time the capability uses as a birth.
fn birth(pid: u32) -> u64 {
    use windows_sys::Win32::{Foundation::*, System::Threading::*};
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    assert!(!handle.is_null());
    let mut times: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [created, exited, kernel, user] = &mut times;
    let ok = unsafe { GetProcessTimes(handle, created, exited, kernel, user) };
    unsafe { CloseHandle(handle) };
    assert_ne!(ok, 0);
    u64::from(times[0].dwLowDateTime) | (u64::from(times[0].dwHighDateTime) << 32)
}

#[test]
fn terminate_kills_a_job_member_but_not_the_shell_a_stale_birth_or_an_outsider() {
    let scratch = Scratch::new();
    let mut session = PtySession::spawn(scratch.config("--hold-child")).unwrap();
    let mut output = Vec::new();
    let mut child = None;
    until(|| {
        while let Ok(Some(PtyOutput::Data(bytes))) = session.try_read() {
            output.extend(bytes);
        }
        // ConPTY may put control sequences anywhere around the line.
        let text = String::from_utf8_lossy(&output);
        let digits = text.split_once("CHILD=").map_or("", |(_, rest)| rest);
        let end = digits.find(|c: char| !c.is_ascii_digit());
        child = end.and_then(|end| digits[..end].parse::<u32>().ok());
        child.is_some()
    });
    let child = child.unwrap();
    let capability = session.inspection_capability().unwrap();
    let mut evidence = capability.capture().unwrap();
    until(|| {
        evidence = capability.capture().unwrap();
        evidence.processes.iter().any(|p| p.identity.pid == child)
    });
    let member = evidence
        .processes
        .iter()
        .find(|p| p.identity.pid == child)
        .unwrap();
    assert!(!member.is_root && member.written_bytes.is_some());
    let member = member.identity;
    let stale = RawProcessIdentity {
        pid: member.pid,
        birth: member.birth + 1,
    };
    let mut outsider =
        shellfox_test_support::hidden_command(env!("CARGO_BIN_EXE_shellfox-pty-test-helper"))
            .arg("--idle")
            .spawn()
            .unwrap();
    let outside = RawProcessIdentity {
        pid: outsider.id(),
        birth: birth(outsider.id()),
    };
    let refused = capability
        .terminate(&[evidence.root, stale, outside])
        .unwrap();
    assert!(refused.is_empty());
    assert!(capability.terminate(&[member]).unwrap() == [member]);
    until(|| {
        let evidence = capability.capture().unwrap();
        evidence.root_alive && evidence.processes.iter().all(|p| p.identity.pid != child)
    });
    assert!(
        outsider.try_wait().unwrap().is_none(),
        "outsider was killed"
    );
    outsider.kill().unwrap();
    outsider.wait().unwrap();
    session.shutdown().unwrap();
}
