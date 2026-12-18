use crate::h3::{pressure::Pressure, statistics::H3Statistics};

/// Timestamped, sequenced copy of the H3 pressure classification.
/// Callers should create it immediately after `Reclaimer::statistics()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PressureSample {
    pub pressure: Pressure,
    pub sampled_at: u64,
    pub sequence: u64,
}
impl PressureSample {
    pub const fn new(pressure: Pressure, sampled_at: u64, sequence: u64) -> Self {
        Self {
            pressure,
            sampled_at,
            sequence,
        }
    }
    pub const fn from_h3(stats: H3Statistics, sampled_at: u64, sequence: u64) -> Self {
        Self::new(stats.pressure, sampled_at, sequence)
    }
}
