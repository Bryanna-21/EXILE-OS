use super::error::{Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Dormant,
    Active,
    Locked,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifecycle {
    phase: Phase,
}
impl Lifecycle {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Dormant,
        }
    }
    pub const fn phase(&self) -> Phase {
        self.phase
    }
    pub fn activate(&mut self, verified: bool) -> Result<()> {
        if self.phase != Phase::Dormant {
            return Err(Error::Inactive);
        }
        if !verified {
            return Err(Error::Trust);
        }
        self.phase = Phase::Active;
        Ok(())
    }
    pub fn lock(&mut self) {
        self.phase = Phase::Locked
    }
}
