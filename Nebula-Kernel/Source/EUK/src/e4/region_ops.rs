//! Region splitting, merging, protection change and range removal (F4).
//!
//! These functions edit *metadata only*. Callers (the address space) run them after
//! the matching page-level operation has succeeded, and use [`slots_needed`] first so
//! the metadata edit itself cannot fail half way: capacity and id supply are checked
//! up front.
use super::{
    canonical::VaRange,
    permissions::Protection,
    region::{Region, RegionError, RegionIds},
    region_tree::RegionMap,
};

/// Boundaries of `range` that fall strictly inside an existing region; each needs one
/// extra region slot (and one id) to split.
pub fn slots_needed<const N: usize>(map: &RegionMap<N>, range: VaRange) -> usize {
    [range.start(), range.end()]
        .into_iter()
        .filter(|&b| {
            map.find(b)
                .is_some_and(|r| r.range.start() != b && r.range.end() != b)
        })
        .count()
}

/// Verifies capacity and id supply for `range`'s boundary splits.
pub fn check_split_budget<const N: usize>(
    map: &RegionMap<N>,
    range: VaRange,
    ids: &RegionIds,
) -> Result<usize, RegionError> {
    let need = slots_needed(map, range);
    if need > map.free_slots() {
        return Err(RegionError::Capacity);
    }
    if (need as u64) > ids.remaining() {
        return Err(RegionError::IdsExhausted);
    }
    Ok(need)
}

/// Splits the region containing `at` so that a region boundary exists at `at`.
/// Returns whether a split happened (`false` if `at` already was a boundary or lies
/// in no region).
pub fn split_at<const N: usize>(
    map: &mut RegionMap<N>,
    at: u64,
    ids: &mut RegionIds,
) -> Result<bool, RegionError> {
    let Some(index) = map.index_of(at) else {
        return Ok(false);
    };
    let region = *map.at(index).ok_or(RegionError::NotFound)?;
    if region.range.start() == at {
        return Ok(false);
    }
    if map.free_slots() == 0 {
        return Err(RegionError::Capacity);
    }
    let (lo, hi) = region.split_at(at, ids.alloc()?)?;
    *map.at_mut(index).ok_or(RegionError::NotFound)? = lo;
    map.insert(hi)?;
    Ok(true)
}

/// Makes `range.start()` and `range.end()` region boundaries.
pub fn carve<const N: usize>(
    map: &mut RegionMap<N>,
    range: VaRange,
    ids: &mut RegionIds,
) -> Result<(), RegionError> {
    if !map.covered(range) {
        return Err(RegionError::Gap);
    }
    check_split_budget(map, range, ids)?;
    split_at(map, range.start(), ids)?;
    split_at(map, range.end(), ids)?;
    Ok(())
}

/// Sets the protection of every region in `range` (after carving) and merges what
/// can be merged. Guard regions are rejected. Returns the number of regions changed.
pub fn set_protection<const N: usize>(
    map: &mut RegionMap<N>,
    range: VaRange,
    prot: Protection,
    ids: &mut RegionIds,
) -> Result<usize, RegionError> {
    if map.overlapping(range).any(Region::is_guard) {
        return Err(RegionError::GuardRegion);
    }
    carve(map, range, ids)?;
    let mut changed = 0;
    for i in 0..map.len() {
        if let Some(r) = map.at_mut(i) {
            if range.contains_range(r.range) {
                if r.prot != prot {
                    changed += 1;
                }
                r.prot = prot;
            }
        }
    }
    merge_all(map);
    Ok(changed)
}

/// Removes every region inside `range` (after carving). Returns how many.
pub fn remove_range<const N: usize>(
    map: &mut RegionMap<N>,
    range: VaRange,
    ids: &mut RegionIds,
) -> Result<usize, RegionError> {
    carve(map, range, ids)?;
    let mut removed = 0;
    let mut i = 0;
    while i < map.len() {
        match map.at(i) {
            Some(r) if range.contains_range(r.range) => {
                map.remove_at(i);
                removed += 1;
            }
            _ => i += 1,
        }
    }
    Ok(removed)
}

/// Merges every mergeable adjacent pair. Returns the number of merges.
pub fn merge_all<const N: usize>(map: &mut RegionMap<N>) -> usize {
    let mut merges = 0;
    let mut i = 0;
    while i + 1 < map.len() {
        let (Some(a), Some(b)) = (map.at(i).copied(), map.at(i + 1).copied()) else {
            break;
        };
        match a.merged(&b) {
            Ok(m) => {
                if let Some(slot) = map.at_mut(i) {
                    *slot = m;
                }
                map.remove_at(i + 1);
                merges += 1;
            }
            Err(_) => i += 1,
        }
    }
    merges
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::region::{Backing, RegionKind, test_support::region};
    use super::*;

    fn map_with(prot: Protection) -> (RegionMap<8>, RegionIds) {
        let mut m = RegionMap::new();
        m.insert(region(
            1,
            0x10000,
            8,
            prot,
            RegionKind::Data,
            Backing::Anonymous,
        ))
        .unwrap();
        (m, RegionIds::new())
    }
    fn r(start: u64, pages: u64) -> VaRange {
        VaRange::new(start, pages * 4096).unwrap()
    }

    #[test]
    fn protect_middle_splits_into_three_then_restores_to_one() {
        let (mut m, mut ids) = map_with(Protection::RW);
        ids.alloc().unwrap(); // id 1 is taken by the first region
        assert_eq!(slots_needed(&m, r(0x12000, 2)), 2);
        assert_eq!(
            set_protection(&mut m, r(0x12000, 2), Protection::READ, &mut ids),
            Ok(1)
        );
        let got: std::vec::Vec<_> = m
            .iter()
            .map(|x| (x.range.start(), x.range.pages(), x.prot))
            .collect();
        assert_eq!(
            got,
            [
                (0x10000, 2, Protection::RW),
                (0x12000, 2, Protection::READ),
                (0x14000, 4, Protection::RW)
            ]
        );
        assert!(m.is_well_formed());
        assert_eq!(
            set_protection(&mut m, r(0x12000, 2), Protection::RW, &mut ids),
            Ok(1)
        );
        assert_eq!(m.len(), 1, "identical neighbours merge back");
        assert_eq!(m.iter().next().unwrap().range.pages(), 8);
    }

    #[test]
    fn split_budget_is_checked_before_any_edit() {
        let mut m = RegionMap::<2>::new();
        m.insert(region(
            1,
            0x10000,
            8,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        ))
        .unwrap();
        let mut ids = RegionIds::new();
        // Needs two extra slots but only one is free.
        let before: std::vec::Vec<_> = m.iter().copied().collect();
        assert_eq!(
            set_protection(&mut m, r(0x12000, 2), Protection::READ, &mut ids),
            Err(RegionError::Capacity)
        );
        assert_eq!(m.iter().copied().collect::<std::vec::Vec<_>>(), before);
        // A one-boundary change fits.
        assert_eq!(
            set_protection(&mut m, r(0x10000, 2), Protection::READ, &mut ids),
            Ok(1)
        );
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn gaps_and_guards_are_refused() {
        let mut m = RegionMap::<8>::new();
        let mut ids = RegionIds::new();
        m.insert(region(
            1,
            0x10000,
            2,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        ))
        .unwrap();
        m.insert(region(
            2,
            0x12000,
            1,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        ))
        .unwrap();
        m.insert(region(
            3,
            0x20000,
            1,
            Protection::RW,
            RegionKind::Data,
            Backing::Anonymous,
        ))
        .unwrap();
        assert_eq!(
            set_protection(&mut m, r(0x10000, 4), Protection::READ, &mut ids),
            Err(RegionError::GuardRegion)
        );
        assert_eq!(
            set_protection(&mut m, r(0x11000, 0x10), Protection::READ, &mut ids),
            Err(RegionError::GuardRegion)
        );
        assert_eq!(
            carve(&mut m, r(0x14000, 1), &mut ids),
            Err(RegionError::Gap)
        );
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn remove_range_cuts_a_hole_in_one_region() {
        let (mut m, mut ids) = map_with(Protection::RW);
        ids.alloc().unwrap();
        assert_eq!(remove_range(&mut m, r(0x13000, 2), &mut ids), Ok(1));
        let got: std::vec::Vec<_> = m.iter().map(|x| (x.range.start(), x.range.end())).collect();
        assert_eq!(got, [(0x10000, 0x13000), (0x15000, 0x18000)]);
        assert!(m.find(0x13000).is_none());
        assert_eq!(
            remove_range(&mut m, r(0x13000, 1), &mut ids),
            Err(RegionError::Gap)
        );
    }

    #[test]
    fn merge_all_never_joins_across_a_hole_or_different_protection() {
        let mut m = RegionMap::<8>::new();
        for (id, s, p) in [
            (1, 0x10000, Protection::RW),
            (2, 0x11000, Protection::RW),
            (3, 0x13000, Protection::RW),
            (4, 0x14000, Protection::READ),
        ] {
            m.insert(region(id, s, 1, p, RegionKind::Data, Backing::Anonymous))
                .unwrap();
        }
        assert_eq!(merge_all(&mut m), 1);
        assert_eq!(m.len(), 3);
        assert!(m.is_well_formed());
    }
}
