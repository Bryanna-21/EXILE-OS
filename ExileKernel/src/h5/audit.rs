use super::{config::H5Config, error::H5Error, lifecycle::WorkerState, telemetry::H5Telemetry};

pub fn validate_config(config: H5Config) -> Result<(), H5Error> {
    config.validate().map(|_| ())
}
pub fn validate_telemetry(stats: H5Telemetry) -> Result<(), H5Error> {
    if stats.reclamation_successes > stats.reclamation_attempts
        || stats.reclamation_failures > stats.reclamation_attempts
        || (stats.worker_state == WorkerState::Running && stats.worker_stops != 0)
    {
        return Err(H5Error::AuditFailure);
    }
    Ok(())
}
