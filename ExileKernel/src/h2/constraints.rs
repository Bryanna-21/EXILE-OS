//! Allocation constraints layered over the H1 address-ordered first-fit allocator.
use super::error::H2Error;

pub const PAGE_SIZE: u64 = 4096;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationConstraints {
    pub pages: u64,
    pub alignment: u64,
    /// Exclusive physical-address ceiling. `u64::MAX` means no additional ceiling.
    pub max_address: u64,
}
impl AllocationConstraints {
    pub const fn new(pages: u64) -> Self {
        Self { pages, alignment: PAGE_SIZE, max_address: u64::MAX }
    }
    pub fn validate(self) -> Result<Self, H2Error> {
        if self.pages == 0 || !self.alignment.is_power_of_two() || self.alignment > (1 << 30) {
            return Err(H2Error::InvalidConstraints);
        }
        self.pages.checked_mul(PAGE_SIZE).ok_or(H2Error::InvalidConstraints)?;
        Ok(self)
    }
}
