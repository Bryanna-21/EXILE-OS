#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H4Statistics {
    pub resources_handed_off: usize,
    pub resources_registered: usize,
    pub leases_relinquished: usize,
    pub registration_failures: usize,
    pub reclaim_failures: usize,
    pub recovery_attempts: usize,
}
