//! Minimal process memory query (Windows) for reporting spike measurements.

use std::ffi::c_void;

#[repr(C)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32GetProcessMemoryInfo(
        process: *mut c_void,
        counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
}

/// `(working_set_bytes, peak_working_set_bytes)`, if available.
#[cfg(windows)]
pub fn process_memory() -> Option<(usize, usize)> {
    let mut counters = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    // SAFETY: valid out pointer and matching struct size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    (ok != 0).then_some((counters.working_set_size, counters.peak_working_set_size))
}

#[cfg(not(windows))]
pub fn process_memory() -> Option<(usize, usize)> {
    None
}

pub fn mib(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

pub fn memory_peak_line() -> String {
    match process_memory() {
        Some((working, peak)) => format!(
            "working_set={:.1} MiB peak_working_set={:.1} MiB",
            mib(working),
            mib(peak)
        ),
        None => "working_set=unknown".to_string(),
    }
}
