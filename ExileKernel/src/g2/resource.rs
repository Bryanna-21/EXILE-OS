//! Validated half-open resource ranges. Physical and port spaces never alias.
use crate::e2::device_id::DeviceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressSpace { Mmio, IoPort }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceOwner(pub DeviceId);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceError { ZeroLength, Overflow, AddressOutOfRange, InvalidPortRange }

/// Half-open `[start, end)` resource interval. `end` is checked at construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceRange {
    pub space: AddressSpace,
    pub start: u64,
    pub end: u64,
}
impl ResourceRange {
    pub fn new(space: AddressSpace, start: u64, length: u64) -> Result<Self, ResourceError> {
        if length == 0 { return Err(ResourceError::ZeroLength); }
        let end = start.checked_add(length).ok_or(ResourceError::Overflow)?;
        match space {
            AddressSpace::Mmio => {
                if end > (1u64 << 52) { return Err(ResourceError::AddressOutOfRange); }
            }
            AddressSpace::IoPort => {
                if start > 0xffff || end > 0x1_0000 { return Err(ResourceError::InvalidPortRange); }
            }
        }
        Ok(Self { space, start, end })
    }
    pub const fn len(self) -> u64 { self.end.saturating_sub(self.start) }
    pub fn validate(self) -> Result<(), ResourceError> {
        if self.start >= self.end { return Err(ResourceError::ZeroLength); }
        match self.space {
            AddressSpace::Mmio if self.end > (1u64 << 52) => Err(ResourceError::AddressOutOfRange),
            AddressSpace::IoPort if self.start > 0xffff || self.end > 0x1_0000 => Err(ResourceError::InvalidPortRange),
            _ => Ok(()),
        }
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.space == other.space && self.start < other.end && other.start < self.end
    }
    pub fn contains(self, other: Self) -> bool {
        self.space == other.space && self.start <= other.start && other.end <= self.end
    }
}
