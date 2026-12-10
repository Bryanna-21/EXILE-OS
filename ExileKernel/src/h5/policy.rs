use super::config::H5Config;
use crate::h3::pressure::Pressure;

/// Response budget only. Candidate eligibility and ordering remain H3-owned.
pub const fn work_budget(config: H5Config, pressure: Pressure) -> usize {
    let index = match pressure {
        Pressure::Normal => 0,
        Pressure::Elevated => 1,
        Pressure::High => 2,
        Pressure::Critical => 3,
    };
    config.max_reclaims_per_step[index]
}
