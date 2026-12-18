use super::error::H5Error;

/// Configurable H5 coordination limits. H3 remains the source of pressure
/// thresholds; this structure configures response work and control timing only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H5Config {
    pub sample_max_age_ticks: u64,
    pub cooldown_ticks: u64,
    pub recovery_samples: u8,
    pub failure_limit: u8,
    pub failure_backoff_ticks: u64,
    /// Indexed Normal, Elevated, High, Critical. Normal must remain zero.
    pub max_reclaims_per_step: [usize; 4],
}
impl H5Config {
    /// Conservative starter policy, not a project-mandated pressure threshold.
    /// All values are overridable by the integration owner.
    pub const fn conservative() -> Self {
        Self {
            sample_max_age_ticks: 50,
            cooldown_ticks: 100,
            recovery_samples: 3,
            failure_limit: 3,
            failure_backoff_ticks: 250,
            max_reclaims_per_step: [0, 1, 2, 4],
        }
    }
    pub fn validate(self) -> Result<Self, H5Error> {
        const MAX_STEP: usize = 32;
        if self.sample_max_age_ticks == 0
            || self.cooldown_ticks == 0
            || self.recovery_samples == 0
            || self.failure_limit == 0
            || self.failure_backoff_ticks == 0
            || self.max_reclaims_per_step[0] != 0
            || self.max_reclaims_per_step.iter().any(|n| *n > MAX_STEP)
        {
            return Err(H5Error::InvalidConfiguration);
        }
        Ok(self)
    }
}
impl Default for H5Config {
    fn default() -> Self {
        Self::conservative()
    }
}
