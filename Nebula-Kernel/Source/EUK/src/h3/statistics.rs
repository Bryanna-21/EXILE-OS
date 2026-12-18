use super::{accounting::Accounting, pressure::Pressure};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H3Statistics {
    pub live_records: usize, pub eligible_records: usize, pub protected_records: usize,
    pub deferred_records: usize, pub quarantined_records: usize,
    pub pinned_records: usize, pub referenced_records: usize,
    pub accounting: Accounting, pub pressure: Pressure,
}
