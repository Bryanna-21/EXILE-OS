//! Stack window geometry (U3). The window starts at the U2 kernel-stack area base, which is
//! 2 MiB aligned, and must fit inside ONE 2 MiB page-table span so that at most one PD and one
//! PT are ever needed (bounded, reusable table memory).
use super::Error;
use crate::kstack::{GUARD_BYTES, MAX_SLOTS, MIN_STACK_BYTES, PAGE};
use crate::u2::layout::KSTACK_AREA_BASE;
use crate::u2::ranges::LARGE_PAGE;

/// Largest supported stack: bounded by the per-transaction journal (one entry per PTE).
pub const MAX_STACK_PAGES: u64 = 56;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    base: u64,
    stack_bytes: u64,
    slots: usize,
}

impl Geometry {
    pub const fn base_address() -> u64 {
        KSTACK_AREA_BASE
    }

    pub fn new(stack_bytes: u64, slots: usize) -> Result<Self, Error> {
        if stack_bytes % PAGE != 0
            || stack_bytes < MIN_STACK_BYTES
            || stack_bytes / PAGE > MAX_STACK_PAGES
            || slots == 0
            || slots > MAX_SLOTS
        {
            return Err(Error::Geometry);
        }
        let span = (stack_bytes + GUARD_BYTES)
            .checked_mul(slots as u64)
            .ok_or(Error::Geometry)?;
        if span > LARGE_PAGE || KSTACK_AREA_BASE % LARGE_PAGE != 0 {
            return Err(Error::Geometry);
        }
        Ok(Self { base: KSTACK_AREA_BASE, stack_bytes, slots })
    }

    pub const fn base(&self) -> u64 {
        self.base
    }
    pub const fn stack_bytes(&self) -> u64 {
        self.stack_bytes
    }
    pub const fn stack_pages(&self) -> u64 {
        self.stack_bytes / PAGE
    }
    pub const fn slots(&self) -> usize {
        self.slots
    }
    /// Bytes covered by slots (guard + stack per slot).
    pub const fn span(&self) -> u64 {
        (self.stack_bytes + GUARD_BYTES) * self.slots as u64
    }
}
