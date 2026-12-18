#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Statistics {
    pub bind_attempts: u64,
    pub bind_successes: u64,
    pub bind_failures: u64,
    pub unregister_attempts: u64,
    pub unregister_successes: u64,
    pub unregister_failures: u64,
    pub recovery_attempts: u64,
    pub recovery_successes: u64,
    pub retired_slots: u64,
    pub high_water: u64,
}
pub(super) fn bump(v: &mut u64) {
    *v = v.saturating_add(1)
}
