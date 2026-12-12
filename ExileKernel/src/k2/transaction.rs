use crate::k2::error::K2Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TxState {
    Prepared,
    Applied,
    Committed,
    RollbackRequired,
    RolledBack,
    Poisoned,
}

pub struct MappingTransaction {
    state: TxState,
}

impl MappingTransaction {
    pub const fn new() -> Self {
        Self { state: TxState::Prepared }
    }

    pub fn state(&self) -> TxState {
        self.state
    }

    pub fn apply(&mut self) -> Result<(), K2Error> {
        if self.state != TxState::Prepared {
            return Err(K2Error::InvalidState);
        }
        self.state = TxState::Applied;
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), K2Error> {
        if self.state != TxState::Applied {
            return Err(K2Error::InvalidState);
        }
        self.state = TxState::Committed;
        Ok(())
    }

    pub fn rollback_required(&mut self) -> Result<(), K2Error> {
        if self.state != TxState::Applied {
            return Err(K2Error::InvalidState);
        }
        self.state = TxState::RollbackRequired;
        Ok(())
    }

    pub fn rollback(&mut self, verified: bool) -> Result<(), K2Error> {
        if self.state != TxState::RollbackRequired {
            return Err(K2Error::InvalidState);
        }
        self.state = if verified { TxState::RolledBack } else { TxState::Poisoned };
        if verified { Ok(()) } else { Err(K2Error::Backend) }
    }
}
