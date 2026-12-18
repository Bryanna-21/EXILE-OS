//! Virtual-memory region metadata (F4).
//!
//! A region says what a virtual range is *for* and who owns it. It does not hold
//! page tables: all mapping state stays in the F3 `PageTableVm`. (F3's own
//! `e3::vm::region::RegionSet` remains available and untouched; F4 regions add
//! ownership, ids, kinds and backing, which that simpler set deliberately lacks.)
use super::{
    canonical::{AddrError, VaRange},
    identity::SpaceHandle,
    permissions::Protection,
};
use crate::e3::vm::geometry::PAGE_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegionId(u32);

impl RegionId {
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Hands out region ids; never reuses one and fails at exhaustion.
#[derive(Debug, Clone, Copy)]
pub struct RegionIds {
    next: u32,
}

impl RegionIds {
    pub const fn new() -> Self {
        Self { next: 1 }
    }
    pub fn alloc(&mut self) -> Result<RegionId, RegionError> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or(RegionError::IdsExhausted)?;
        Ok(RegionId(id))
    }
    /// How many more ids can be handed out.
    pub const fn remaining(&self) -> u64 {
        (u32::MAX - self.next) as u64
    }
}

impl Default for RegionIds {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    Data,
    Code,
    Stack,
    Heap,
    /// Never mapped; any access is a fatal fault.
    Guard,
    /// Borrowed physical (device or shared) memory.
    Device,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backing {
    /// Guard regions only.
    None,
    /// Zero-filled owned frames, mapped eagerly.
    Anonymous,
    /// Zero-filled owned frames, mapped on first touch.
    Demand,
    /// A fixed physical range starting at `phys_base`; the VM does not own the frames.
    Borrowed { phys_base: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionError {
    Overlap,
    Capacity,
    NotFound,
    /// The region's owner is not this address space.
    Foreign,
    /// Split/merge arguments are invalid.
    BadSplit,
    /// The requested range is not completely covered by regions.
    Gap,
    /// The operation is not allowed on a guard region.
    GuardRegion,
    IdsExhausted,
    /// Backing physical arithmetic overflowed.
    Arithmetic,
    Addr(AddrError),
}

impl From<AddrError> for RegionError {
    fn from(e: AddrError) -> Self {
        Self::Addr(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub id: RegionId,
    pub owner: SpaceHandle,
    pub range: VaRange,
    pub prot: Protection,
    pub kind: RegionKind,
    pub backing: Backing,
}

impl Region {
    pub const fn new(
        id: RegionId,
        owner: SpaceHandle,
        range: VaRange,
        prot: Protection,
        kind: RegionKind,
        backing: Backing,
    ) -> Self {
        Self {
            id,
            owner,
            range,
            prot,
            kind,
            backing,
        }
    }

    pub const fn is_guard(&self) -> bool {
        matches!(self.kind, RegionKind::Guard)
    }

    /// Physical page backing virtual page `va`, for `Borrowed` regions.
    pub fn borrowed_physical(&self, va: u64) -> Option<u64> {
        let Backing::Borrowed { phys_base } = self.backing else {
            return None;
        };
        if !self.range.contains(va) || va % PAGE_SIZE != 0 {
            return None;
        }
        phys_base.checked_add(va - self.range.start())
    }

    /// Splits at `at`; the upper half receives `upper_id`. A borrowed backing is
    /// advanced so each page keeps its physical target.
    pub fn split_at(&self, at: u64, upper_id: RegionId) -> Result<(Region, Region), RegionError> {
        if self.is_guard() {
            return Err(RegionError::GuardRegion);
        }
        let (lo, hi) = self.range.split_at(at).map_err(|_| RegionError::BadSplit)?;
        let upper_backing = match self.backing {
            Backing::Borrowed { phys_base } => Backing::Borrowed {
                phys_base: phys_base
                    .checked_add(lo.len())
                    .ok_or(RegionError::Arithmetic)?,
            },
            other => other,
        };
        Ok((
            Region { range: lo, ..*self },
            Region {
                id: upper_id,
                range: hi,
                backing: upper_backing,
                ..*self
            },
        ))
    }

    /// Two regions merge when they are adjacent, owned by the same space, identical
    /// in kind and protection, and their backing continues without a seam.
    pub fn can_merge(&self, next: &Region) -> bool {
        if self.is_guard() || next.is_guard() {
            return false;
        }
        if self.owner != next.owner
            || self.kind != next.kind
            || self.prot != next.prot
            || !self.range.precedes(next.range)
        {
            return false;
        }
        match (self.backing, next.backing) {
            (Backing::Anonymous, Backing::Anonymous) | (Backing::Demand, Backing::Demand) => true,
            (Backing::Borrowed { phys_base: a }, Backing::Borrowed { phys_base: b }) => {
                a.checked_add(self.range.len()) == Some(b)
            }
            _ => false,
        }
    }

    pub fn merged(&self, next: &Region) -> Result<Region, RegionError> {
        if !self.can_merge(next) {
            return Err(RegionError::BadSplit);
        }
        Ok(Region {
            range: self.range.join(next.range)?,
            ..*self
        })
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;
    use crate::e4::identity::SpaceTable;

    pub fn owner() -> SpaceHandle {
        let mut t = SpaceTable::<(), 1>::new();
        t.insert_with::<()>(|_| Ok(())).unwrap();
        let handle = t.handles().next().unwrap();
        handle
    }

    pub fn region(
        id: u32,
        start: u64,
        pages: u64,
        prot: Protection,
        kind: RegionKind,
        backing: Backing,
    ) -> Region {
        Region::new(
            RegionId(id),
            owner(),
            VaRange::new(start, pages * PAGE_SIZE).unwrap(),
            prot,
            kind,
            backing,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn split_keeps_borrowed_pages_pointing_at_the_same_frames() {
        let r = region(
            1,
            0x10000,
            4,
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: 0x9000_0000,
            },
        );
        let (lo, hi) = r.split_at(0x12000, RegionId(2)).unwrap();
        assert_eq!(lo.borrowed_physical(0x11000), Some(0x9000_1000));
        assert_eq!(hi.borrowed_physical(0x12000), Some(0x9000_2000));
        assert_eq!(hi.borrowed_physical(0x13000), Some(0x9000_3000));
        assert_eq!(hi.borrowed_physical(0x11000), None);
        assert_eq!((lo.id.get(), hi.id.get()), (1, 2));
    }

    #[test]
    fn guard_regions_neither_split_nor_merge() {
        let g = region(
            1,
            0x1000,
            2,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        );
        assert_eq!(
            g.split_at(0x2000, RegionId(2)).err(),
            Some(RegionError::GuardRegion)
        );
        let h = region(
            2,
            0x3000,
            2,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        );
        assert!(!g.can_merge(&h));
    }

    #[test]
    fn merge_requires_matching_everything_and_no_physical_seam() {
        let a = region(
            1,
            0x10000,
            2,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        let b = region(
            2,
            0x12000,
            2,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert_eq!(a.merged(&b).unwrap().range.pages(), 4);
        let ro = region(
            3,
            0x12000,
            2,
            Protection::READ,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert!(!a.can_merge(&ro));
        let demand = region(
            4,
            0x12000,
            2,
            Protection::RW,
            RegionKind::Data,
            Backing::Demand,
        );
        assert!(!a.can_merge(&demand));
        let gap = region(
            5,
            0x13000,
            1,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        );
        assert!(!a.can_merge(&gap));
        let d1 = region(
            6,
            0x20000,
            2,
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: 0x8000_0000,
            },
        );
        let d2 = region(
            7,
            0x22000,
            2,
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: 0x8000_2000,
            },
        );
        let seam = region(
            8,
            0x22000,
            2,
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: 0x8100_0000,
            },
        );
        assert!(d1.can_merge(&d2) && !d1.can_merge(&seam));
    }

    #[test]
    fn id_allocator_never_wraps() {
        let mut ids = RegionIds { next: u32::MAX - 1 };
        assert_eq!(ids.alloc().unwrap().get(), u32::MAX - 1);
        assert_eq!(ids.alloc(), Err(RegionError::IdsExhausted));
    }

    #[test]
    fn split_overflow_in_physical_backing_is_reported() {
        let r = region(
            1,
            0x10000,
            4,
            Protection::RW,
            RegionKind::Device,
            Backing::Borrowed {
                phys_base: u64::MAX - 0xfff,
            },
        );
        assert_eq!(
            r.split_at(0x12000, RegionId(2)).err(),
            Some(RegionError::Arithmetic)
        );
    }
}
