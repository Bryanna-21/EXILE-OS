use crate::k2::{error::K2Error, guards::GuardedStack};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackState {
    Allocated,
    Active,
    Retiring,
    Reclaimed,
}

pub struct KernelStack {
    pub id: u32,
    pub generation: u32,
    pub layout: GuardedStack,
    pub state: StackState,
}

impl KernelStack {
    pub fn activate(&mut self) -> Result<(), K2Error> {
        if self.state != StackState::Allocated {
            return Err(K2Error::InvalidState);
        }
        self.layout.validate()?;
        self.state = StackState::Active;
        Ok(())
    }

    pub fn retire(&mut self, not_current: bool, tlb_done: bool) -> Result<(), K2Error> {
        if self.state != StackState::Active || !not_current || !tlb_done {
            return Err(K2Error::InvalidState);
        }
        self.state = StackState::Retiring;
        Ok(())
    }

    pub fn reclaim(&mut self) -> Result<(), K2Error> {
        if self.state != StackState::Retiring {
            return Err(K2Error::InvalidState);
        }
        self.state = StackState::Reclaimed;
        Ok(())
    }
}
