use super::{
    config::H5Config, error::H5Error, lifecycle::WorkerState, policy, pressure::PressureController,
    rate_limit::RateLimiter, sample::PressureSample, telemetry::H5Telemetry,
    worker::WorkerLifecycle,
};
use crate::h3::{coordinator::Reclaimer, error::H3Error, pressure::Pressure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H5StepOutcome {
    pub pressure: Pressure,
    pub planned: usize,
    pub attempted: usize,
    pub reclaimed: usize,
    /// H3 lease pages relinquished, not a claim that H1 physical free pages rose.
    pub pages_relinquished: u64,
    pub suppressed: bool,
    pub no_progress: bool,
    pub failure: Option<H3Error>,
}

pub struct H5Coordinator {
    config: H5Config,
    pressure: PressureController,
    limiter: RateLimiter,
    worker: WorkerLifecycle,
    telemetry: H5Telemetry,
    last_sequence: Option<u64>,
    last_sample_at: Option<u64>,
    last_now: Option<u64>,
    consecutive_failures: u8,
    retry_after: Option<u64>,
}
impl H5Coordinator {
    pub fn new(config: H5Config) -> Result<Self, H5Error> {
        let config = config.validate()?;
        Ok(Self {
            config,
            pressure: PressureController::new(),
            limiter: RateLimiter::new(),
            worker: WorkerLifecycle::new(),
            telemetry: H5Telemetry::default(),
            last_sequence: None,
            last_sample_at: None,
            last_now: None,
            consecutive_failures: 0,
            retry_after: None,
        })
    }
    pub fn start(&mut self) -> Result<(), H5Error> {
        self.worker.start()?;
        self.telemetry.worker_starts = self.telemetry.worker_starts.saturating_add(1);
        self.sync_worker_state();
        Ok(())
    }
    pub fn shutdown(&mut self) -> Result<(), H5Error> {
        self.worker.shutdown()?;
        self.telemetry.worker_stops = self.telemetry.worker_stops.saturating_add(1);
        self.sync_worker_state();
        Ok(())
    }
    pub fn restart(&mut self) -> Result<(), H5Error> {
        self.worker.restart()?;
        self.retry_after = None;
        self.consecutive_failures = 0;
        self.limiter.reset();
        self.sync_worker_state();
        self.telemetry.recovery_events = self.telemetry.recovery_events.saturating_add(1);
        Ok(())
    }
    pub const fn state(&self) -> WorkerState {
        self.worker.state()
    }
    pub const fn telemetry(&self) -> H5Telemetry {
        self.telemetry
    }

    /// One synchronous, bounded coordination step. The caller supplies a fresh
    /// H3 statistics snapshot and a monotonic kernel tick. `&mut` borrowing
    /// serializes access; this method is not interrupt-safe or SMP-self-locking.
    pub fn tick<const R: usize, const A: usize, const N: usize>(
        &mut self,
        reclaimer: &mut Reclaimer<'_, '_, R, A, N>,
        sample: PressureSample,
        now: u64,
    ) -> Result<H5StepOutcome, H5Error> {
        if self.last_now.is_some_and(|last| now < last) {
            return Err(H5Error::ClockRegression);
        }
        self.last_now = Some(now);
        if sample.sampled_at > now {
            return Err(H5Error::SampleFromFuture);
        }
        if now.saturating_sub(sample.sampled_at) > self.config.sample_max_age_ticks {
            self.telemetry.stale_samples = self.telemetry.stale_samples.saturating_add(1);
            return Err(H5Error::StaleSample);
        }
        if let Some(last) = self.last_sequence {
            if sample.sequence == last {
                self.telemetry.coalesced_samples =
                    self.telemetry.coalesced_samples.saturating_add(1);
                self.telemetry.suppressed_requests =
                    self.telemetry.suppressed_requests.saturating_add(1);
                return Ok(H5StepOutcome {
                    pressure: self.pressure.current(),
                    suppressed: true,
                    ..H5StepOutcome::default()
                });
            }
            if sample.sequence < last {
                return Err(H5Error::SequenceRegression);
            }
        }
        if self
            .last_sample_at
            .is_some_and(|last| sample.sampled_at < last)
        {
            return Err(H5Error::ClockRegression);
        }
        if self.worker.state() == WorkerState::Paused {
            if self.retry_after.is_some_and(|deadline| now >= deadline) {
                self.worker.resume()?;
                self.retry_after = None;
                self.sync_worker_state();
            } else {
                self.telemetry.suppressed_requests =
                    self.telemetry.suppressed_requests.saturating_add(1);
                return Ok(H5StepOutcome {
                    pressure: self.pressure.current(),
                    suppressed: true,
                    ..H5StepOutcome::default()
                });
            }
        }
        self.worker.begin()?;
        let result = self.tick_running(reclaimer, sample, now);
        if self.worker.state() == WorkerState::Running {
            self.worker.finish()?;
        }
        self.sync_worker_state();
        result
    }

    fn tick_running<const R: usize, const A: usize, const N: usize>(
        &mut self,
        reclaimer: &mut Reclaimer<'_, '_, R, A, N>,
        sample: PressureSample,
        now: u64,
    ) -> Result<H5StepOutcome, H5Error> {
        self.last_sequence = Some(sample.sequence);
        self.last_sample_at = Some(sample.sampled_at);
        self.telemetry.samples_accepted = self.telemetry.samples_accepted.saturating_add(1);
        if let Some(transition) = self
            .pressure
            .observe(sample.pressure, self.config.recovery_samples)
        {
            self.telemetry.previous_pressure = Some(transition.previous);
            self.telemetry.pressure = transition.current;
            self.telemetry.pressure_transitions =
                self.telemetry.pressure_transitions.saturating_add(1);
        }
        let current = self.pressure.current();
        let budget = policy::work_budget(self.config, current);
        let mut outcome = H5StepOutcome {
            pressure: current,
            ..H5StepOutcome::default()
        };
        if budget == 0 {
            return Ok(outcome);
        }

        self.telemetry.triggers = self.telemetry.triggers.saturating_add(1);
        if !self.limiter.permits(now) {
            self.telemetry.suppressed_requests =
                self.telemetry.suppressed_requests.saturating_add(1);
            outcome.suppressed = true;
            return Ok(outcome);
        }
        self.limiter.record(now, self.config.cooldown_ticks);
        let plan = reclaimer
            .plan(&reclaimer.policy())
            .map_err(H5Error::Reclaimer)?;
        outcome.planned = plan.len;
        if outcome.planned == 0 {
            outcome.no_progress = true;
            self.telemetry.no_progress_events = self.telemetry.no_progress_events.saturating_add(1);
            return Ok(outcome);
        }
        for candidate in plan.iter().take(budget) {
            outcome.attempted = outcome.attempted.saturating_add(1);
            self.telemetry.reclamation_attempts =
                self.telemetry.reclamation_attempts.saturating_add(1);
            match reclaimer.reclaim(candidate.id) {
                Ok(done) => {
                    outcome.reclaimed = outcome.reclaimed.saturating_add(1);
                    outcome.pages_relinquished =
                        outcome.pages_relinquished.saturating_add(done.pages);
                    self.telemetry.reclamation_successes =
                        self.telemetry.reclamation_successes.saturating_add(1);
                    self.telemetry.pages_relinquished =
                        self.telemetry.pages_relinquished.saturating_add(done.pages);
                    self.consecutive_failures = 0;
                }
                Err(error) => {
                    outcome.failure = Some(error);
                    self.telemetry.reclamation_failures =
                        self.telemetry.reclamation_failures.saturating_add(1);
                    self.telemetry.last_error = Some(error);
                    self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                    if self.consecutive_failures >= self.config.failure_limit {
                        self.worker.pause()?;
                        self.retry_after =
                            Some(now.saturating_add(self.config.failure_backoff_ticks));
                        self.sync_worker_state();
                    }
                    break;
                }
            }
        }
        if outcome.attempted > 0 && outcome.reclaimed == 0 {
            outcome.no_progress = true;
            self.telemetry.no_progress_events = self.telemetry.no_progress_events.saturating_add(1);
        }
        reclaimer.audit().map_err(|_| {
            self.worker.fault();
            self.sync_worker_state();
            H5Error::AuditFailure
        })?;
        Ok(outcome)
    }

    fn sync_worker_state(&mut self) {
        self.telemetry.worker_state = self.worker.state();
    }
    pub fn audit<const R: usize, const A: usize, const N: usize>(
        &self,
        reclaimer: &Reclaimer<'_, '_, R, A, N>,
    ) -> Result<(), H5Error> {
        if self.telemetry.reclamation_successes > self.telemetry.reclamation_attempts
            || self.telemetry.reclamation_failures > self.telemetry.reclamation_attempts
            || self.telemetry.pressure != self.pressure.current()
        {
            return Err(H5Error::AuditFailure);
        }
        reclaimer.audit().map_err(|_| H5Error::AuditFailure)
    }
}
