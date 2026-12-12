use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TickConfig {
    pub hz: u32,
    pub max_deferred: u32,
}

impl TickConfig {
    pub fn validate(self) -> Result<Self, K2Error> {
        if self.hz == 0 || self.hz > 10_000 || self.max_deferred == 0 {
            Err(K2Error::InvalidRange)
        } else {
            Ok(self)
        }
    }
}

pub struct TickCounter {
    ticks: u64,
}

impl TickCounter {
    pub const fn new() -> Self {
        Self { ticks: 0 }
    }

    pub fn tick(&mut self) -> u64 {
        self.ticks = self.ticks.saturating_add(1);
        self.ticks
    }

    pub fn now(&self) -> u64 {
        self.ticks
    }
}
