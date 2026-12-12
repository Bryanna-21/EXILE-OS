use crate::k2::{error::K2Error, memory::PAGE_SIZE};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GuardedStack {
    pub guard_start: u64,
    pub stack_start: u64,
    pub stack_bytes: u64,
}

impl GuardedStack {
    pub fn validate(self) -> Result<(), K2Error> {
        if self.guard_start % PAGE_SIZE != 0
            || self.stack_start % PAGE_SIZE != 0
            || self.stack_bytes == 0
            || self.stack_bytes % PAGE_SIZE != 0
        {
            return Err(K2Error::Unaligned);
        }
        if self.guard_start.checked_add(PAGE_SIZE) != Some(self.stack_start) {
            return Err(K2Error::InvalidRange);
        }
        self.stack_start
            .checked_add(self.stack_bytes)
            .ok_or(K2Error::Overflow)?;
        Ok(())
    }

    pub fn guard_unmapped(self, mapped_start: u64, mapped_bytes: u64) -> Result<bool, K2Error> {
        self.validate()?;
        let mapped_end = mapped_start
            .checked_add(mapped_bytes)
            .ok_or(K2Error::Overflow)?;
        Ok(!(mapped_start <= self.guard_start && self.guard_start < mapped_end))
    }
}
