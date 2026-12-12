use crate::k2::{
    error::K2Error, memory::PhysRange, permissions::Permissions,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mapping {
    pub virtual_start: u64,
    pub physical: PhysRange,
    pub permissions: Permissions,
}

impl Mapping {
    pub fn validate(self) -> Result<(), K2Error> {
        self.physical.validate()?;
        self.permissions.validate()?;
        if self.virtual_start % 4096 != 0 {
            return Err(K2Error::Unaligned);
        }
        self.end()?;
        Ok(())
    }

    pub fn end(self) -> Result<u64, K2Error> {
        self.virtual_start
            .checked_add(self.physical.bytes)
            .ok_or(K2Error::Overflow)
    }
}
