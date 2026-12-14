unsafe extern "C" {
    fn zgit_footprint() -> u64;
}
pub(crate) fn footprint() -> u64 {
    // The call reads the footprint of this process.
    unsafe { zgit_footprint() }
}

pub(crate) fn relieve(bytes: usize) {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut libc::malloc_zone_t, goal: usize) -> usize;
    }
    // A null zone asks all allocators to release unused pages.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), bytes) };
}
pub(crate) fn usage(pid: i32) -> Option<libc::rusage_info_v4> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // The buffer matches the requested version of the process record.
    let result = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast()) };
    if result != 0 {
        return None;
    }
    // The kernel filled the record.
    Some(unsafe { usage.assume_init() })
}

pub(crate) fn child_footprint(pid: u32) -> Option<u64> {
    usage(pid as i32).map(|u| u.ri_phys_footprint)
}
