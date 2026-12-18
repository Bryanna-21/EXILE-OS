//! Binding lifecycle with an explicit non-activation terminal state.
use super::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Discovered,
    CapabilitiesRead,
    Matched,
    ResourcesReserved,
    Bound,
    Released,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifecycle {
    state: State,
}

impl Lifecycle {
    pub const fn new() -> Self {
        Self { state: State::Discovered }
    }

    pub const fn state(self) -> State {
        self.state
    }

    pub const fn can_release(self) -> bool {
        matches!(
            self.state,
            State::ResourcesReserved | State::Bound | State::Failed
        )
    }

    pub fn advance(&mut self, next: State) -> Result<()> {
        let valid = matches!(
            (self.state, next),
            (State::Discovered, State::CapabilitiesRead)
                | (State::CapabilitiesRead, State::Matched)
                | (State::Matched, State::ResourcesReserved)
                | (State::ResourcesReserved, State::Bound)
                | (State::ResourcesReserved, State::Released)
                | (State::Bound, State::Released)
                | (State::Failed, State::Released)
        );
        if !valid {
            return Err(Error::InvalidState);
        }
        self.state = next;
        Ok(())
    }

    pub fn fail(&mut self) {
        self.state = State::Failed;
    }
}
