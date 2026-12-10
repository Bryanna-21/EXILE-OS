use super::lifecycle::WorkerState;
use crate::h3::pressure::Pressure;

/// H5 event counters are coordination telemetry, never physical-memory totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H5Telemetry {
    pub pressure: Pressure,
    pub previous_pressure: Option<Pressure>,
    pub pressure_transitions: u64,
    pub samples_accepted: u64,
    pub stale_samples: u64,
    pub coalesced_samples: u64,
    pub triggers: u64,
    pub suppressed_requests: u64,
    pub reclamation_attempts: u64,
    pub reclamation_successes: u64,
    pub reclamation_failures: u64,
    pub pages_relinquished: u64,
    pub no_progress_events: u64,
    pub recovery_events: u64,
    pub worker_starts: u64,
    pub worker_stops: u64,
    pub worker_state: WorkerState,
    pub last_error: Option<crate::h3::H3Error>,
}
impl Default for H5Telemetry {
    fn default() -> Self {
        Self {
            pressure: Pressure::Normal,
            previous_pressure: None,
            pressure_transitions: 0,
            samples_accepted: 0,
            stale_samples: 0,
            coalesced_samples: 0,
            triggers: 0,
            suppressed_requests: 0,
            reclamation_attempts: 0,
            reclamation_successes: 0,
            reclamation_failures: 0,
            pages_relinquished: 0,
            no_progress_events: 0,
            recovery_events: 0,
            worker_starts: 0,
            worker_stops: 0,
            worker_state: WorkerState::Dormant,
            last_error: None,
        }
    }
}
