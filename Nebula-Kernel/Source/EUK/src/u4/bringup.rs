//! Lifecycle of trap bring-up in the high-half kernel. The order is part of the safety
//! argument: the IDT may only be loaded after the preflight proved the live mappings, and
//! "verified" may only be claimed after the loaded IDT delivered a real exception.
use super::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing done.
    Idle,
    /// Preflight against the live tables passed.
    Checked,
    /// GDT/TSS/IDT loaded.
    Loaded,
    /// A real exception was delivered and returned through the loaded IDT.
    Verified,
}

#[derive(Debug)]
pub struct Bringup {
    phase: Phase,
}

impl Bringup {
    /// `kernel_root_active` must come from U2's verified activation outcome.
    pub fn begin(kernel_root_active: bool) -> Result<Self, Error> {
        if !kernel_root_active {
            return Err(Error::NotActive);
        }
        Ok(Self { phase: Phase::Idle })
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    fn step(&mut self, from: Phase, to: Phase) -> Result<(), Error> {
        if self.phase != from {
            return Err(Error::BadTransition);
        }
        self.phase = to;
        Ok(())
    }

    pub fn preflight_passed(&mut self) -> Result<(), Error> {
        self.step(Phase::Idle, Phase::Checked)
    }
    pub fn loaded(&mut self) -> Result<(), Error> {
        self.step(Phase::Checked, Phase::Loaded)
    }
    /// Record completion only after a real exception returned through the loaded IDT.
    pub(super) fn exception_returned(&mut self) -> Result<(), Error> {
        self.step(Phase::Loaded, Phase::Verified)
    }
}
