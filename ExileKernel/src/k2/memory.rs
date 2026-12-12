use crate::k2::error::K2Error;

pub const PAGE_SIZE: u64 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysRange {
    pub start: u64,
    pub bytes: u64,
}

impl PhysRange {
    pub fn end(self) -> Result<u64, K2Error> {
        self.start.checked_add(self.bytes).ok_or(K2Error::Overflow)
    }

    pub fn validate(self) -> Result<(), K2Error> {
        if self.bytes == 0 {
            return Err(K2Error::InvalidRange);
        }
        if self.start % PAGE_SIZE != 0 || self.bytes % PAGE_SIZE != 0 {
            return Err(K2Error::Unaligned);
        }
        self.end()?;
        Ok(())
    }

    pub fn overlaps(self, other: Self) -> Result<bool, K2Error> {
        Ok(self.start < other.end()? && other.start < self.end()?)
    }
}
