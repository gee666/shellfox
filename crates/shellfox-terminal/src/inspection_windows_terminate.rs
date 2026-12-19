//! The only process control on an inspection capability: kill named members
//! of the retained Job, never its root shell or supervisor.
use super::{verify_member, InspectionFailure, OwnedInspection, RawProcessIdentity};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

impl OwnedInspection {
    pub(in crate::inspection) fn terminate(
        &self,
        targets: &[RawProcessIdentity],
    ) -> Result<Vec<RawProcessIdentity>, InspectionFailure> {
        let job = self.job.as_raw_handle().cast();
        let mut killed = Vec::new();
        for target in targets {
            // By PID: the held root handle keeps its PID unique, and a reused
            // supervisor PID only spares a process.
            if target.pid == self.root_identity.pid || target.pid == self.supervisor.pid {
                continue;
            }
            // The handle pins this exact process, so birth and Job membership
            // proven on it hold for the kill too.
            let Some(process) = open_terminate(target.pid) else {
                continue;
            };
            let handle = process.as_raw_handle().cast();
            if verify_member(job, handle).is_ok_and(|identity| identity == *target)
                // SAFETY: a live handle with PROCESS_TERMINATE opened above.
                && unsafe { TerminateProcess(handle, 1) } != 0
            {
                killed.push(*target);
            }
        }
        Ok(killed)
    }
}

fn open_terminate(pid: u32) -> Option<OwnedHandle> {
    let handle = unsafe {
        OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        )
    };
    // SAFETY: OpenProcess returned a fresh handle owned only by this value.
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle.cast()) })
}
