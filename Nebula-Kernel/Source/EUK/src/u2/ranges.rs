//! Checked physical and virtual span operations (U2). All page arithmetic goes through here.
//!
//! Physical addresses are `Phys` (always < 2^52) and spans are `crate::range::PhysRange`;
//! virtual addresses and spans are `crate::virt_addr::{VirtAddr, VirtRange}`. Physical and
//! virtual values never share a type, so passing one where the other is expected does not
//! compile.
use super::Error;
use crate::range::PhysRange;
use crate::virt_addr::{VirtAddr, VirtRange};

pub const PAGE: u64 = 4096;
pub const LARGE_PAGE: u64 = 2 * 1024 * 1024;
/// Architectural physical-address limit (52 bits).
pub const PHYS_LIMIT: u64 = 1 << 52;
/// First address of the canonical upper half.
pub const KERNEL_HALF_START: u64 = 0xFFFF_8000_0000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Phys(u64);

impl Phys {
    pub const fn new(value: u64) -> Result<Self, Error> {
        if value >= PHYS_LIMIT {
            Err(Error::PhysTooWide)
        } else {
            Ok(Self(value))
        }
    }
    pub const fn get(self) -> u64 {
        self.0
    }
    pub const fn is_page_aligned(self) -> bool {
        self.0 & (PAGE - 1) == 0
    }
    pub fn checked_add(self, n: u64) -> Result<Self, Error> {
        Self::new(self.0.checked_add(n).ok_or(Error::Overflow)?)
    }
}

pub fn page_aligned(v: u64) -> bool {
    v & (PAGE - 1) == 0
}

pub fn align_up_page(v: u64) -> Result<u64, Error> {
    Ok(v.checked_add(PAGE - 1).ok_or(Error::Overflow)? & !(PAGE - 1))
}

/// A physical span that is page aligned at both ends and entirely below `PHYS_LIMIT`.
pub fn phys_span(start: u64, end: u64) -> Result<PhysRange, Error> {
    let r = PhysRange::new(start, end)?;
    if !page_aligned(start) || !page_aligned(end) {
        return Err(Error::Unaligned);
    }
    if end > PHYS_LIMIT {
        return Err(Error::PhysTooWide);
    }
    Ok(r)
}

/// A virtual span that is page aligned, canonical and entirely inside the kernel half.
pub fn kernel_span(start: u64, end: u64) -> Result<VirtRange, Error> {
    if !page_aligned(start) || !page_aligned(end) {
        return Err(Error::Unaligned);
    }
    if start < KERNEL_HALF_START {
        return Err(if start >> 47 == 0 { Error::NotKernelHalf } else { Error::NonCanonical });
    }
    // `end` may be 2^64 (one past the top page) only through `from_len`; reject here instead.
    let a = VirtAddr::new(start)?;
    let b = VirtAddr::new(end)?;
    Ok(VirtRange::new(a, b)?)
}

/// Same shape as `kernel_span` but for a (start, length) pair; overflow is an error.
pub fn kernel_span_len(start: u64, len: u64) -> Result<VirtRange, Error> {
    let end = start.checked_add(len).ok_or(Error::Overflow)?;
    kernel_span(start, end)
}

/// Number of 4 KiB pages in a page-aligned virtual span.
pub fn pages(r: &VirtRange) -> u64 {
    r.len() / PAGE
}

/// True if `a` lies inside the kernel half.
pub fn is_kernel_half(a: u64) -> bool {
    a >= KERNEL_HALF_START
}

/// A fixed-capacity set of pairwise-disjoint virtual spans. `insert` is the only way to add.
#[derive(Clone)]
pub struct SpanSet<const N: usize> {
    items: [Option<VirtRange>; N],
    len: usize,
}

impl<const N: usize> SpanSet<N> {
    pub const fn new() -> Self {
        Self { items: [None; N], len: 0 }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = VirtRange> + '_ {
        self.items[..self.len].iter().flatten().copied()
    }
    pub fn overlaps(&self, r: &VirtRange) -> bool {
        self.iter().any(|x| x.overlaps(*r))
    }
    pub fn contains_addr(&self, a: VirtAddr) -> bool {
        self.iter().any(|x| x.contains(a))
    }
    pub fn insert(&mut self, r: VirtRange) -> Result<(), Error> {
        if self.overlaps(&r) {
            return Err(Error::PlanOverlap);
        }
        if self.len == N {
            return Err(Error::PlanCapacity);
        }
        self.items[self.len] = Some(r);
        self.len += 1;
        Ok(())
    }
}

impl<const N: usize> Default for SpanSet<N> {
    fn default() -> Self {
        Self::new()
    }
}
