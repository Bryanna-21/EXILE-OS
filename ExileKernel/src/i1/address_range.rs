//! Checked range arithmetic layered over G2's `ResourceRange`.
use crate::g2::resource::{AddressSpace, ResourceRange};

use super::error::{I1Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckedRange(ResourceRange);

impl CheckedRange {
    pub fn new(space: AddressSpace, start: u64, len: u64) -> Result<Self> {
        Ok(Self(ResourceRange::new(space, start, len)?))
    }
    /// Re-validates a range that may have been built without going through `new`.
    pub fn from_resource(range: ResourceRange) -> Result<Self> {
        range.validate()?;
        Ok(Self(range))
    }
    pub const fn get(self) -> ResourceRange {
        self.0
    }
    pub const fn space(self) -> AddressSpace {
        self.0.space
    }
    pub const fn start(self) -> u64 {
        self.0.start
    }
    pub const fn end(self) -> u64 {
        self.0.end
    }
    pub const fn len(self) -> u64 {
        self.0.len()
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.0.overlaps(other.0)
    }
    pub fn contains(self, other: Self) -> bool {
        self.0.contains(other.0)
    }
    pub fn is_aligned(self, alignment: u64) -> Result<bool> {
        if alignment == 0 || !alignment.is_power_of_two() {
            return Err(I1Error::BadAlignment);
        }
        Ok(self.0.start & (alignment - 1) == 0)
    }
    /// Sub-window `[start+offset, start+offset+len)`, which must lie within `self`.
    pub fn sub_range(self, offset: u64, len: u64) -> Result<Self> {
        if len == 0 {
            return Err(I1Error::ZeroLength);
        }
        let start = self.0.start.checked_add(offset).ok_or(I1Error::Overflow)?;
        let end = start.checked_add(len).ok_or(I1Error::Overflow)?;
        if end > self.0.end {
            return Err(I1Error::OutOfRange);
        }
        Self::new(self.0.space, start, len)
    }
}

pub fn checked_align_up(value: u64, alignment: u64) -> Result<u64> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return Err(I1Error::BadAlignment);
    }
    let mask = alignment - 1;
    value
        .checked_add(mask)
        .map(|v| v & !mask)
        .ok_or(I1Error::Overflow)
}
