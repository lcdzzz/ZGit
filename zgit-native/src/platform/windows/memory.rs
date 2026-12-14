use super::Handle;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::{
    Memory::{GetProcessHeap, HeapCompact},
    ProcessStatus::*,
    Threading::*,
};

#[derive(Debug)]
pub(crate) struct Sample {
    pub working_set: u64,
    pub private_working_set: Option<u64>,
    pub private_bytes: u64,
    pub peak_working_set: u64,
}
fn sample(handle: HANDLE) -> Option<Sample> {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // Both versions share the EX prefix. The kernel writes at most cb bytes.
    unsafe {
        let extended = K32GetProcessMemoryInfo(handle, (&raw mut m).cast(), m.cb) != 0;
        if !extended {
            m.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            if K32GetProcessMemoryInfo(handle, (&raw mut m).cast(), m.cb) == 0 {
                return None;
            }
        }
        Some(Sample {
            working_set: m.WorkingSetSize as u64,
            private_working_set: extended.then_some(m.PrivateWorkingSetSize as u64),
            private_bytes: m.PrivateUsage as u64,
            peak_working_set: m.PeakWorkingSetSize as u64,
        })
    }
}
impl Sample {
    fn budget(&self) -> u64 {
        self.private_bytes
            .max(self.private_working_set.filter(|n| *n > 0).unwrap_or(self.working_set))
    }
}
pub(crate) fn footprint() -> u64 {
    // The pseudo-handle belongs to the current process.
    let Some(m) = sample(unsafe { GetCurrentProcess() }) else {
        return 0;
    };
    if m.peak_working_set == 0 {
        return 0;
    }
    m.budget()
}

#[cfg(test)]
#[test]
fn report_windows_memory_counters() {
    // Windows owns the pseudo-handle for this process.
    let counters = sample(unsafe { GetCurrentProcess() }).unwrap();
    eprintln!("Windows memory in bytes {counters:?}");
    assert!(counters.working_set > 0 && counters.peak_working_set >= counters.working_set);
    assert!(counters.private_bytes > 0 && counters.budget() >= counters.private_bytes);
}
pub(crate) fn relieve(_: usize) {
    // The default heap serializes access. Do not trim live working pages.
    unsafe {
        HeapCompact(GetProcessHeap(), 0);
    }
}
pub(crate) fn child_footprint(pid: u32) -> Option<u64> {
    // The child can exit before the handle opens.
    let child = Handle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) }).ok()?;
    sample(child.0).map(|info| info.budget())
}
