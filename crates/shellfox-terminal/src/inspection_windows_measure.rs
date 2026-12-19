//! Counters for `session stats` and the resource guard, read through the held
//! query handle only.
use super::RawProcessIdentity;
use std::{mem, ptr};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{GetProcessIoCounters, IO_COUNTERS},
    },
};

pub(super) struct Measured {
    pub parent_pid: Option<u32>,
    pub memory_bytes: Option<u64>,
    pub started_ms: Option<u64>,
    pub written_bytes: Option<u64>,
}

/// Parent PID, working set, start time and bytes written.
pub(super) fn measure(handle: HANDLE, identity: RawProcessIdentity) -> Measured {
    #[repr(C)]
    struct BasicInformation {
        exit_status: i32,
        peb: usize,
        affinity: usize,
        priority: i32,
        pid: usize,
        parent: usize,
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: HANDLE,
            class: u32,
            info: *mut std::ffi::c_void,
            size: u32,
            returned: *mut u32,
        ) -> i32;
    }
    let mut basic: BasicInformation = unsafe { mem::zeroed() };
    // SAFETY: class 0 (ProcessBasicInformation) fills exactly this struct on a query handle.
    let parent_pid = (unsafe {
        NtQueryInformationProcess(
            handle,
            0,
            (&mut basic as *mut BasicInformation).cast(),
            mem::size_of::<BasicInformation>() as u32,
            ptr::null_mut(),
        )
    } >= 0)
        .then(|| u32::try_from(basic.parent).ok())
        .flatten();
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { mem::zeroed() };
    counters.cb = mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the counters struct is sized and owned here; limited query access suffices.
    let memory_bytes = (unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) }
        != 0)
        .then_some(counters.WorkingSetSize as u64);
    let mut io: IO_COUNTERS = unsafe { mem::zeroed() };
    // SAFETY: fills this owned struct; limited query access suffices.
    let written_bytes =
        (unsafe { GetProcessIoCounters(handle, &mut io) } != 0).then_some(io.WriteTransferCount);
    // FILETIME counts 100 ns from 1601; the Unix epoch is 11644473600 s later.
    let started_ms = identity
        .birth
        .checked_sub(116_444_736_000_000_000)
        .map(|t| t / 10_000);
    Measured {
        parent_pid,
        memory_bytes,
        started_ms,
        written_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{open_query, process_identity};
    use std::os::windows::io::AsRawHandle;
    #[test]
    fn this_process_reports_its_parent_working_set_start_and_writes() {
        let handle = open_query(std::process::id()).unwrap();
        let identity = process_identity(handle.as_raw_handle().cast()).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp");
        std::fs::create_dir_all(&root).unwrap();
        let probe = root.join(format!("measure-probe-{}", std::process::id()));
        std::fs::write(&probe, [0; 64]).unwrap();
        std::fs::remove_file(probe).unwrap();
        let measured = super::measure(handle.as_raw_handle().cast(), identity);
        assert!(measured.parent_pid.is_some_and(|p| p > 0));
        assert!(measured.memory_bytes.is_some_and(|m| m > 0));
        assert!(measured.written_bytes.is_some_and(|w| w > 0));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert!(measured
            .started_ms
            .is_some_and(|s| s <= now + 1000 && s + 3_600_000 > now));
    }
}
