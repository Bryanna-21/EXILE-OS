//! Ordered region index (F4): a fixed-capacity sorted array with binary search.
//!
//! Despite the module name it is an array-backed ordered map, not a pointer tree:
//! the kernel profile cannot allocate, and `N` is small. Regions are kept sorted by
//! start address and never overlap, so lookup is `O(log N)` and insertion `O(N)`.
use super::{
    canonical::VaRange,
    region::{Region, RegionError},
};

pub struct RegionMap<const N: usize> {
    items: [Option<Region>; N],
    len: usize,
}

impl<const N: usize> RegionMap<N> {
    pub const fn new() -> Self {
        Self {
            items: [None; N],
            len: 0,
        }
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub const fn free_slots(&self) -> usize {
        N - self.len
    }

    pub(super) fn at(&self, index: usize) -> Option<&Region> {
        if index < self.len {
            self.items[index].as_ref()
        } else {
            None
        }
    }
    pub(super) fn at_mut(&mut self, index: usize) -> Option<&mut Region> {
        if index < self.len {
            self.items[index].as_mut()
        } else {
            None
        }
    }

    /// Index of the first region whose start is `>= start`.
    fn lower_bound(&self, start: u64) -> usize {
        let (mut lo, mut hi) = (0, self.len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.items[mid] {
                Some(r) if r.range.start() < start => lo = mid + 1,
                _ => hi = mid,
            }
        }
        lo
    }

    /// Index of the region containing `address`.
    pub(super) fn index_of(&self, address: u64) -> Option<usize> {
        let i = self.lower_bound(address.checked_add(1).unwrap_or(u64::MAX));
        let i = i.checked_sub(1)?;
        self.items[i]
            .filter(|r| r.range.contains(address))
            .map(|_| i)
    }

    pub fn find(&self, address: u64) -> Option<&Region> {
        self.index_of(address).and_then(|i| self.at(i))
    }

    pub fn get(&self, start: u64) -> Option<&Region> {
        let i = self.lower_bound(start);
        self.at(i).filter(|r| r.range.start() == start)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Region> {
        self.items[..self.len].iter().filter_map(Option::as_ref)
    }

    pub fn overlapping(&self, range: VaRange) -> impl Iterator<Item = &Region> {
        self.iter().filter(move |r| r.range.overlaps(range))
    }

    pub fn would_overlap(&self, range: VaRange) -> bool {
        self.overlapping(range).next().is_some()
    }

    /// True when regions tile `range` completely with no gap.
    pub fn covered(&self, range: VaRange) -> bool {
        let mut cursor = range.start();
        for r in self.overlapping(range) {
            if r.range.start() > cursor {
                return false;
            }
            cursor = cursor.max(r.range.end());
            if cursor >= range.end() {
                return true;
            }
        }
        cursor >= range.end()
    }

    pub fn insert(&mut self, region: Region) -> Result<(), RegionError> {
        if self.len == N {
            return Err(RegionError::Capacity);
        }
        if self.would_overlap(region.range) {
            return Err(RegionError::Overlap);
        }
        let pos = self.lower_bound(region.range.start());
        let mut i = self.len;
        while i > pos {
            self.items[i] = self.items[i - 1];
            i -= 1;
        }
        self.items[pos] = Some(region);
        self.len += 1;
        Ok(())
    }

    pub(super) fn remove_at(&mut self, index: usize) -> Option<Region> {
        if index >= self.len {
            return None;
        }
        let removed = self.items[index].take();
        for i in index..self.len - 1 {
            self.items[i] = self.items[i + 1];
        }
        self.items[self.len - 1] = None;
        self.len -= 1;
        removed
    }

    pub fn remove(&mut self, start: u64) -> Result<Region, RegionError> {
        let i = self.lower_bound(start);
        match self.at(i) {
            Some(r) if r.range.start() == start => self.remove_at(i).ok_or(RegionError::NotFound),
            _ => Err(RegionError::NotFound),
        }
    }

    /// Lowest page-aligned start within `within` that has `len` bytes free of regions.
    pub fn find_gap(&self, within: VaRange, len: u64) -> Option<u64> {
        if len == 0 || len % 4096 != 0 {
            return None;
        }
        let mut cursor = within.start();
        for r in self.iter() {
            if r.range.end() <= cursor {
                continue;
            }
            if r.range.start() >= within.end() {
                break;
            }
            if r.range.start() > cursor && r.range.start() - cursor >= len {
                return Some(cursor);
            }
            cursor = cursor.max(r.range.end());
        }
        let end = cursor.checked_add(len)?;
        (end <= within.end()).then_some(cursor)
    }

    /// Structural check used by tests and the reclaim audit: sorted, non-overlapping,
    /// and every slot beyond `len` empty.
    pub fn is_well_formed(&self) -> bool {
        let mut prev_end = 0u64;
        for (i, slot) in self.items.iter().enumerate() {
            match (i < self.len, slot) {
                (true, Some(r)) => {
                    if r.range.start() < prev_end {
                        return false;
                    }
                    prev_end = r.range.end();
                }
                (false, None) => {}
                _ => return false,
            }
        }
        true
    }
}

impl<const N: usize> Default for RegionMap<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{
        permissions::Protection,
        region::{Backing, RegionKind, test_support::region},
    };
    use super::*;

    fn data(id: u32, start: u64, pages: u64) -> Region {
        region(
            id,
            start,
            pages,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        )
    }

    #[test]
    fn keeps_order_finds_by_binary_search_and_rejects_overlap() {
        let mut m = RegionMap::<8>::new();
        for (id, start) in [(1, 0x50000), (2, 0x10000), (3, 0x30000)] {
            m.insert(data(id, start, 2)).unwrap();
        }
        assert!(m.is_well_formed());
        assert_eq!(
            m.iter().map(|r| r.id.get()).collect::<std::vec::Vec<_>>(),
            [2, 3, 1]
        );
        assert_eq!(m.find(0x31fff).unwrap().id.get(), 3);
        assert_eq!(m.find(0x32000), None);
        assert_eq!(m.find(0xf000), None);
        assert_eq!(m.insert(data(9, 0x11000, 2)), Err(RegionError::Overlap));
        assert_eq!(m.insert(data(9, 0xf000, 2)), Err(RegionError::Overlap));
        assert!(
            m.insert(data(9, 0x12000, 1)).is_ok(),
            "abutting is not overlapping"
        );
        assert_eq!(m.get(0x30000).unwrap().id.get(), 3);
        assert!(m.get(0x31000).is_none());
    }

    #[test]
    fn capacity_and_removal_compact_the_array() {
        let mut m = RegionMap::<2>::new();
        m.insert(data(1, 0x10000, 1)).unwrap();
        m.insert(data(2, 0x20000, 1)).unwrap();
        assert_eq!(m.insert(data(3, 0x30000, 1)), Err(RegionError::Capacity));
        assert_eq!(m.remove(0x10000).unwrap().id.get(), 1);
        assert_eq!(m.remove(0x10000), Err(RegionError::NotFound));
        assert_eq!(m.len(), 1);
        assert!(m.is_well_formed());
        m.insert(data(3, 0x5000, 1)).unwrap();
        assert_eq!(m.iter().next().unwrap().id.get(), 3);
    }

    #[test]
    fn coverage_and_gap_search() {
        let mut m = RegionMap::<8>::new();
        m.insert(data(1, 0x10000, 2)).unwrap();
        m.insert(data(2, 0x12000, 2)).unwrap();
        m.insert(data(3, 0x20000, 1)).unwrap();
        assert!(m.covered(VaRange::new(0x11000, 0x2000).unwrap()));
        assert!(m.covered(VaRange::new(0x10000, 0x4000).unwrap()));
        assert!(
            !m.covered(VaRange::new(0x10000, 0x5000).unwrap()),
            "hole at 0x14000"
        );
        assert!(!m.covered(VaRange::new(0xf000, 0x2000).unwrap()));
        let within = VaRange::new(0x10000, 0x20000).unwrap();
        assert_eq!(m.find_gap(within, 0x1000), Some(0x14000));
        assert_eq!(
            m.find_gap(within, 0xd000),
            Some(0x21000),
            "after the last region"
        );
        assert_eq!(m.find_gap(within, 0x10000), None);
        assert_eq!(m.find_gap(within, 0), None);
    }
}
