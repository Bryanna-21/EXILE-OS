use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrapState {
    Uninitialized,
    TablesBuilt,
    Loaded,
    FaultReady,
}

pub struct TrapLifecycle {
    state: TrapState,
}

impl TrapLifecycle {
    pub const fn new() -> Self {
        Self { state: TrapState::Uninitialized }
    }

    pub fn tables_built(&mut self) -> Result<(), K2Error> {
        if self.state != TrapState::Uninitialized {
            return Err(K2Error::InvalidState);
        }
        self.state = TrapState::TablesBuilt;
        Ok(())
    }

    pub fn loaded(&mut self, interrupts_disabled: bool) -> Result<(), K2Error> {
        if self.state != TrapState::TablesBuilt {
            return Err(K2Error::InvalidState);
        }
        if !interrupts_disabled {
            return Err(K2Error::InterruptsActive);
        }
        self.state = TrapState::Loaded;
        Ok(())
    }

    pub fn fault_ready(&mut self) -> Result<(), K2Error> {
        if self.state != TrapState::Loaded {
            return Err(K2Error::InvalidState);
        }
        self.state = TrapState::FaultReady;
        Ok(())
    }
}
