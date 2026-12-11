#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Statistics {
    pub allocation_attempts: u64,
    pub allocation_successes: u64,
    pub allocation_failures: u64,
    pub release_successes: u64,
    pub release_failures: u64,
    pub recovery_successes: u64,
    pub retired_slots: u64,
    pub high_water: u64,
}
pub(super) fn bump(value: &mut u64) {
    *value = value.saturating_add(1);
}
