//! Ends the terminals' processes when the daemon dies without cleaning up. Windows only.
//!
//! A Windows job object ends its processes when the last handle to it closes, which happens
//! however the daemon ends. It holds each terminal's console host and shell. What those start is
//! left out, so an editor opened from a terminal survives.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

struct Job(HANDLE);
// SAFETY: a job handle may be used from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

/// The daemon's one job. It is never closed on purpose: that happens when the daemon ends.
fn job() -> Option<&'static Job> {
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    let create = || {
        // SAFETY: plain calls with a zeroed structure of the size that is passed along.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            let limits = (&raw const limits).cast::<c_void>();
            let set = !job.is_null() && SetInformationJobObject(job, JobObjectExtendedLimitInformation, limits, size) != 0;
            set.then_some(Job(job))
        }
    };
    JOB.get_or_init(create).as_ref()
}

/// Puts the daemon's own children into the job: the shells and the console hosts, which Windows
/// starts without telling which one belongs to which terminal.
pub fn hold_children() {
    let Some(job) = job() else { return };
    // SAFETY: handles are checked before use and closed once, and the entry has its size set.
    unsafe {
        let processes = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if processes == INVALID_HANDLE_VALUE {
            return;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(processes, &mut entry) != 0;
        while more {
            if entry.th32ParentProcessID == std::process::id() {
                let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, entry.th32ProcessID);
                if !process.is_null() {
                    // Fails harmlessly for one that is in it already.
                    AssignProcessToJobObject(job.0, process);
                    CloseHandle(process);
                }
            }
            more = Process32NextW(processes, &mut entry) != 0;
        }
        CloseHandle(processes);
    }
}
