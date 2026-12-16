use core::sync::atomic::{AtomicU64, Ordering};
pub struct Statistics {
    planned: AtomicU64,
    activated: AtomicU64,
    removed: AtomicU64,
    failures: AtomicU64,
}
impl Statistics {
    pub const fn new() -> Self {
        Self {
            planned: AtomicU64::new(0),
            activated: AtomicU64::new(0),
            removed: AtomicU64::new(0),
            failures: AtomicU64::new(0),
        }
    }
    pub fn planned(&self) {
        self.planned.fetch_add(1, Ordering::Relaxed);
    }
    pub fn activated(&self) {
        self.activated.fetch_add(1, Ordering::Relaxed);
    }
    pub fn removed(&self) {
        self.removed.fetch_add(1, Ordering::Relaxed);
    }
    pub fn failed(&self) {
        self.failures.fetch_add(1, Ordering::Relaxed);
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            planned: self.planned.load(Ordering::Relaxed),
            activated: self.activated.load(Ordering::Relaxed),
            removed: self.removed.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub planned: u64,
    pub activated: u64,
    pub removed: u64,
    pub failures: u64,
}
