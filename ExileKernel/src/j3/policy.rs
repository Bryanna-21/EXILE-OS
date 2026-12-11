use super::{
    error::{J3Error, Result},
    request::DeliveryRequest,
};

pub const MAX_DELIVERY_TIMEOUT_TICKS: u64 = 60_000;
pub const DEFAULT_MAX_IN_FLIGHT: u32 = 64;
pub const MAX_DELIVERY_SLOTS: usize = 256;
pub const MAX_DEFERRED_COMPLETIONS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryPolicy {
    max_timeout_ticks: u64,
    max_in_flight: u32,
}
impl DeliveryPolicy {
    pub fn new(max_timeout_ticks: u64, max_in_flight: u32) -> Result<Self> {
        if max_timeout_ticks == 0
            || max_timeout_ticks > MAX_DELIVERY_TIMEOUT_TICKS
            || max_in_flight == 0
            || max_in_flight as usize > MAX_DELIVERY_SLOTS
        {
            return Err(J3Error::InvalidDeadline);
        }
        Ok(Self {
            max_timeout_ticks,
            max_in_flight,
        })
    }
    pub const fn conservative() -> Self {
        Self {
            max_timeout_ticks: 1_000,
            max_in_flight: DEFAULT_MAX_IN_FLIGHT,
        }
    }
    pub const fn max_timeout_ticks(self) -> u64 {
        self.max_timeout_ticks
    }
    pub const fn max_in_flight(self) -> u32 {
        self.max_in_flight
    }
    pub fn validate(&self, request: DeliveryRequest, now: u64) -> Result<()> {
        if request.sequence == 0 {
            return Err(J3Error::InvalidSequence);
        }
        if request.deadline <= now {
            return Err(J3Error::InvalidDeadline);
        }
        let span = request
            .deadline
            .checked_sub(now)
            .ok_or(J3Error::InvalidDeadline)?;
        if span > self.max_timeout_ticks {
            return Err(J3Error::TimeoutTooLong);
        }
        Ok(())
    }
}
