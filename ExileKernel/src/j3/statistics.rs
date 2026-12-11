#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Statistics {
    pub admission_attempts: u64,
    pub admitted: u64,
    pub rejected: u64,
    pub dispatch_attempts: u64,
    pub dispatched: u64,
    pub acknowledgements: u64,
    pub deferred: u64,
    pub completions: u64,
    pub cancellations: u64,
    pub expirations: u64,
    pub recoveries: u64,
    pub queue_full: u64,
    pub retired_slots: u64,
    pub current_in_flight: u32,
    pub high_water: u32,
}
pub(super) fn bump(value: &mut u64) {
    *value = value.saturating_add(1);
}
