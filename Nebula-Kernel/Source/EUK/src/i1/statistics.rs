//! Bounded counters and diagnostic snapshots. All counters saturate; none allocate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub reserve_attempts: u64,
    pub reserve_ok: u64,
    pub rejected_invalid: u64,
    pub rejected_policy: u64,
    pub rejected_conflict: u64,
    pub rejected_ram_overlap: u64,
    pub rejected_exhausted: u64,
    pub release_ok: u64,
    pub release_rejected: u64,
    pub release_partial_failures: u64,
    pub recovered: u64,
    pub stale_rejections: u64,
    pub retired_slots: u64,
    pub high_water: u32,
}

pub(crate) fn bump(counter: &mut u64) {
    *counter = counter.saturating_add(1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticSnapshot {
    pub capacity: u16,
    pub live: u16,
    pub pending_release: u16,
    pub retired_slots: u16,
    pub devices: u16,
    pub stats: Stats,
}
