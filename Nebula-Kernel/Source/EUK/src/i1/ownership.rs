//! Ownership checks and the narrow boundary to CPU physical memory.
//!
//! I1 resources live in device address space (MMIO windows and I/O ports). They are *not*
//! physical frames: H1 stays the only frame inventory and H2 the only frame-ownership
//! authority. I1 therefore never creates, borrows or fabricates an H2 handle. The one
//! relationship that matters is negative: a decoded MMIO window must not overlap RAM that H1
//! manages. `RamGuard` is that explicit boundary; the kernel supplies H1's usable ranges.
use crate::g2::resource::AddressSpace;

use super::error::{I1Error, Result};
use super::types::HolderId;

pub trait RamGuard {
    /// True if the half-open range `[start, end)` in `space` overlaps managed RAM.
    fn overlaps_ram(&self, space: AddressSpace, start: u64, end: u64) -> bool;
}

/// Explicit opt-out for contexts that have no RAM map (host unit tests, I/O-only users).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRamGuard;
impl RamGuard for NoRamGuard {
    fn overlaps_ram(&self, _: AddressSpace, _: u64, _: u64) -> bool {
        false
    }
}

/// Guard over caller-supplied half-open `(start, end)` RAM ranges. Port space never overlaps RAM.
#[derive(Debug, Clone, Copy)]
pub struct SliceRamGuard<'a> {
    ranges: &'a [(u64, u64)],
}
impl<'a> SliceRamGuard<'a> {
    pub const fn new(ranges: &'a [(u64, u64)]) -> Self {
        Self { ranges }
    }
}
impl RamGuard for SliceRamGuard<'_> {
    fn overlaps_ram(&self, space: AddressSpace, start: u64, end: u64) -> bool {
        space == AddressSpace::Mmio && self.ranges.iter().any(|&(s, e)| s < end && start < e)
    }
}

/// Only the holder that made a reservation may release it.
pub fn check_caller(
    record_holder: HolderId,
    handle_holder: HolderId,
    caller: HolderId,
) -> Result<()> {
    if record_holder != handle_holder || record_holder != caller {
        return Err(I1Error::WrongCaller);
    }
    Ok(())
}
