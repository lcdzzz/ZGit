use crate::platform::memory::{child_footprint, footprint, relieve};
use anyhow::Result;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

pub(crate) const TARGET: u64 = 150_000_000;
const WALK_GROWTH_LIMIT: u64 = 256_000_000;
const GIT_PROCESS_LIMIT: u64 = 512_000_000;
const TRIM_INTERVAL: Duration = Duration::from_secs(5);
static READER: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn read<T>(load: impl FnOnce() -> Result<T>) -> Result<T> {
    let mut last_trim = READER.lock().unwrap_or_else(|e| e.into_inner());
    let result = load();
    if last_trim.is_none_or(|last| last.elapsed() >= TRIM_INTERVAL) {
        let excess = footprint().saturating_sub(TARGET);
        if excess > 0 {
            relieve(excess as usize);
            *last_trim = Some(Instant::now());
        }
    }
    result
}

pub(crate) fn compact_history() -> bool {
    footprint() > TARGET
}

#[derive(Clone, Copy)]
pub(crate) struct WalkMemory(u64);

impl Default for WalkMemory {
    fn default() -> Self {
        Self(footprint())
    }
}

impl WalkMemory {
    pub(crate) fn exceeded(self) -> bool {
        self.grew_too_much(footprint())
    }
    fn grew_too_much(self, used: u64) -> bool {
        self.0 != 0 && used.saturating_sub(self.0) >= WALK_GROWTH_LIMIT
    }
}

pub(crate) fn stop_read(pid: u32) -> bool {
    child_footprint(pid).is_some_and(|used| used >= GIT_PROCESS_LIMIT)
}

#[cfg(test)]
mod tests;
