//! Runs this app ahead of ordinary programs, as Task Manager does. It's needed most when the PC is at its busiest, and it
//! uses little time itself.

use std::ptr::null;
use windows_sys::Win32::System::{JobObjects::*, Threading::*};

/// Start before anything else. Windows doesn't pass a raised priority on to the processes WebView2 starts. A job does, and
/// nobody has to look for them. The job ends with the app.
pub fn raise() {
    let mut limits = JOBOBJECT_BASIC_LIMIT_INFORMATION { LimitFlags: JOB_OBJECT_LIMIT_PRIORITY_CLASS, PriorityClass: ABOVE_NORMAL_PRIORITY_CLASS, ..Default::default() };
    // SAFETY: `limits` is the struct this call takes, with its true size. The job's handle stays open for as long as the app
    // runs. If any of this fails, the app only runs at the usual priority.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if !job.is_null() {
            SetInformationJobObject(job, JobObjectBasicLimitInformation, (&raw mut limits).cast(), size_of_val(&limits) as u32);
            AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}
