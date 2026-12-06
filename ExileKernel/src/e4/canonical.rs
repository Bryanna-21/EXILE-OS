//! Canonical-address and virtual-range validation (F4).
//!
//! Every range that enters the F4 layer goes through [`VaRange::new`], which checks
//! alignment, length, overflow, canonical form, the user/kernel half and the reserved
//! null and top guard pages. The half rules are those of `e3::vm::layout`, which F3
//! already enforces for every mapping; F4 reuses them rather than restating them.
use crate::e3::vm::{
    geometry::{self, PAGE_SIZE},
    layout::{self, LayoutError},
};

pub use crate::e3::vm::layout::AddressClass as Half;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrError {
    NonCanonical,
    Overflow,
    Unaligned,
    Empty,
    /// The range is not wholly inside the user half or wholly inside the kernel half,
    /// or it touches the null page.
    OutsideHalf,
    /// The range covers the reserved top page.
    ReservedGuard,
    /// A split point is not strictly inside the range.
    BadSplit,
}

impl From<LayoutError> for AddrError {
    fn from(e: LayoutError) -> Self {
        match e {
            LayoutError::NonCanonical => Self::NonCanonical,
            LayoutError::Overflow => Self::Overflow,
            LayoutError::OutsideClass => Self::OutsideHalf,
            LayoutError::ReservedGuard => Self::ReservedGuard,
        }
    }
}

/// Which half of the canonical space an address is in.
pub fn half_of(address: u64) -> Result<Half, AddrError> {
    if !geometry::is_canonical(address) {
        return Err(AddrError::NonCanonical);
    }
    Ok(if address < geometry::USER_CANONICAL_END {
        Half::User
    } else {
        Half::Kernel
    })
}

pub const fn is_page_aligned(address: u64) -> bool {
    address & (PAGE_SIZE - 1) == 0
}

/// Rounds down to a page boundary.
pub const fn page_floor(address: u64) -> u64 {
    address & !(PAGE_SIZE - 1)
}

/// Rounds up to a page boundary, failing instead of wrapping.
pub fn page_ceil(address: u64) -> Result<u64, AddrError> {
    address
        .checked_add(PAGE_SIZE - 1)
        .map(page_floor)
        .ok_or(AddrError::Overflow)
}

/// A non-empty, page-aligned, canonical `[start, end)` range inside one half.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaRange {
    start: u64,
    end: u64,
}

impl VaRange {
    pub fn new(start: u64, len: u64) -> Result<Self, AddrError> {
        if len == 0 {
            return Err(AddrError::Empty);
        }
        if !is_page_aligned(start) || !is_page_aligned(len) {
            return Err(AddrError::Unaligned);
        }
        let half = half_of(start)?;
        let end = layout::validate_range(start, len, half)?;
        Ok(Self { start, end })
    }

    pub fn from_bounds(start: u64, end: u64) -> Result<Self, AddrError> {
        let len = end.checked_sub(start).ok_or(AddrError::Overflow)?;
        Self::new(start, len)
    }

    pub const fn start(self) -> u64 {
        self.start
    }
    pub const fn end(self) -> u64 {
        self.end
    }
    pub const fn len(self) -> u64 {
        self.end - self.start
    }
    pub const fn pages(self) -> u64 {
        (self.end - self.start) / PAGE_SIZE
    }
    pub fn half(self) -> Half {
        if self.start < geometry::USER_CANONICAL_END {
            Half::User
        } else {
            Half::Kernel
        }
    }
    pub const fn contains(self, address: u64) -> bool {
        self.start <= address && address < self.end
    }
    pub const fn contains_range(self, other: VaRange) -> bool {
        self.start <= other.start && other.end <= self.end
    }
    pub const fn overlaps(self, other: VaRange) -> bool {
        self.start < other.end && other.start < self.end
    }
    /// True when `other` begins exactly where `self` ends.
    pub const fn precedes(self, other: VaRange) -> bool {
        self.end == other.start
    }
    pub fn intersect(self, other: VaRange) -> Option<VaRange> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start < end).then_some(VaRange { start, end })
    }
    /// Splits at `at`, which must be page aligned and strictly inside the range.
    pub fn split_at(self, at: u64) -> Result<(VaRange, VaRange), AddrError> {
        if !is_page_aligned(at) {
            return Err(AddrError::Unaligned);
        }
        if at <= self.start || at >= self.end {
            return Err(AddrError::BadSplit);
        }
        Ok((
            VaRange {
                start: self.start,
                end: at,
            },
            VaRange {
                start: at,
                end: self.end,
            },
        ))
    }
    /// Joins two adjacent ranges (`self` immediately before `next`).
    pub fn join(self, next: VaRange) -> Result<VaRange, AddrError> {
        if !self.precedes(next) {
            return Err(AddrError::BadSplit);
        }
        Ok(VaRange {
            start: self.start,
            end: next.end,
        })
    }
    pub fn pages_iter(self) -> PageIter {
        PageIter {
            next: self.start,
            end: self.end,
        }
    }
}

/// Iterates page base addresses of a range; cannot overflow because the range end
/// was validated and addresses only advance while below it.
#[derive(Debug, Clone, Copy)]
pub struct PageIter {
    next: u64,
    end: u64,
}

impl Iterator for PageIter {
    type Item = u64;
    fn next(&mut self) -> Option<u64> {
        if self.next >= self.end {
            return None;
        }
        let v = self.next;
        self.next += PAGE_SIZE;
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn rejects_bad_ranges_with_specific_errors() {
        assert_eq!(VaRange::new(0x4000, 0), Err(AddrError::Empty));
        assert_eq!(VaRange::new(0x4001, 0x1000), Err(AddrError::Unaligned));
        assert_eq!(VaRange::new(0x4000, 0x1001), Err(AddrError::Unaligned));
        assert_eq!(
            VaRange::new(0, 0x1000),
            Err(AddrError::OutsideHalf),
            "null page"
        );
        assert_eq!(
            VaRange::new(0x0000_8000_0000_0000, 0x1000),
            Err(AddrError::NonCanonical)
        );
        assert_eq!(
            VaRange::new(0x0000_7fff_ffff_f000, 0x2000),
            Err(AddrError::NonCanonical),
            "crosses into the hole"
        );
        assert_eq!(
            VaRange::new(0xffff_ffff_ffff_f000, 0x1000),
            Err(AddrError::Overflow),
            "top page: start + len wraps"
        );
        assert_eq!(
            VaRange::new(0xffff_8000_0000_0000, u64::MAX & !0xfff),
            Err(AddrError::Overflow)
        );
    }

    #[test]
    fn halves_and_page_math() {
        let u = VaRange::new(0x1000, 0x3000).unwrap();
        let k = VaRange::new(0xffff_8000_0000_0000, 0x1000).unwrap();
        assert_eq!((u.half(), k.half()), (Half::User, Half::Kernel));
        assert_eq!(u.pages(), 3);
        assert_eq!(
            u.pages_iter().collect::<std::vec::Vec<_>>(),
            [0x1000, 0x2000, 0x3000]
        );
        assert_eq!(half_of(0x0000_8000_0000_0000), Err(AddrError::NonCanonical));
        assert_eq!(page_floor(0x1fff), 0x1000);
        assert_eq!(page_ceil(0x1001), Ok(0x2000));
        assert_eq!(page_ceil(u64::MAX), Err(AddrError::Overflow));
    }

    #[test]
    fn split_join_overlap_intersect() {
        let r = VaRange::new(0x1000, 0x4000).unwrap();
        let (a, b) = r.split_at(0x3000).unwrap();
        assert_eq!((a.end(), b.start()), (0x3000, 0x3000));
        assert_eq!(r.split_at(0x1000), Err(AddrError::BadSplit));
        assert_eq!(r.split_at(0x5000), Err(AddrError::BadSplit));
        assert_eq!(r.split_at(0x2800), Err(AddrError::Unaligned));
        assert_eq!(a.join(b), Ok(r));
        assert_eq!(b.join(a), Err(AddrError::BadSplit));
        assert!(a.overlaps(r) && !a.overlaps(b));
        assert_eq!(
            r.intersect(VaRange::new(0x4000, 0x4000).unwrap())
                .map(|x| (x.start(), x.end())),
            Some((0x4000, 0x5000))
        );
        assert_eq!(a.intersect(b), None);
        assert!(r.contains_range(a) && !a.contains_range(r));
    }
}
