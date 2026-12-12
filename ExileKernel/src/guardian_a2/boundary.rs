//! Region boundaries with checked arithmetic.
//! SPDX-License-Identifier: Apache-2.0

use super::error::{A2Error, Result};
use super::types::{MAX_REGION_LEN, PAGE_SIZE};

/// A page-aligned, nonempty, bounded half-open range `[start, start+len)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Boundary {
    start: u64,
    len: u64,
}

impl Boundary {
    pub const fn new(start: u64, len: u64) -> Result<Self> {
        if len == 0 {
            return Err(A2Error::InvalidBoundary);
        }
        if len > MAX_REGION_LEN {
            return Err(A2Error::RegionTooLarge);
        }
        // PAGE_SIZE is a power of two, so masking tests alignment exactly.
        if start & (PAGE_SIZE - 1) != 0 || len & (PAGE_SIZE - 1) != 0 {
            return Err(A2Error::Misaligned);
        }
        match start.checked_add(len) {
            Some(_) => Ok(Self { start, len }),
            None => Err(A2Error::BoundaryOverflow),
        }
    }

    pub const fn start(self) -> u64 {
        self.start
    }

    pub const fn len(self) -> u64 {
        self.len
    }

    /// Exclusive end. `new` proved this cannot overflow.
    pub const fn end(self) -> u64 {
        self.start.saturating_add(self.len)
    }

    pub const fn contains(self, addr: u64) -> bool {
        addr >= self.start && addr < self.end()
    }

    pub const fn overlaps(self, other: Boundary) -> bool {
        self.start < other.end() && other.start < self.end()
    }
}
