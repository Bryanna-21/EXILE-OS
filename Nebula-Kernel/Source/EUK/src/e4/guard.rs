//! Guard regions and stack-guard fault identification (F4).
//!
//! F3 already keeps a `GuardSet` inside the VM that makes mapping over a reserved
//! range fail. F4 adds the *region-level* meaning: which guard protects which stack,
//! so a fault on a guard can be reported as a stack overflow rather than a bare
//! "not present".
use super::{
    canonical::{AddrError, VaRange},
    region::{Region, RegionId, RegionKind},
    region_tree::RegionMap,
};
use crate::e3::vm::geometry::PAGE_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardedStack {
    pub guard: VaRange,
    pub stack: VaRange,
}

/// Lays out a downward-growing stack of `stack_pages` with `guard_pages` immediately
/// below it. All arithmetic is checked.
pub fn plan_guarded_stack(
    stack_start: u64,
    stack_pages: u64,
    guard_pages: u64,
) -> Result<GuardedStack, AddrError> {
    if guard_pages == 0 || stack_pages == 0 {
        return Err(AddrError::Empty);
    }
    let guard_len = guard_pages
        .checked_mul(PAGE_SIZE)
        .ok_or(AddrError::Overflow)?;
    let stack_len = stack_pages
        .checked_mul(PAGE_SIZE)
        .ok_or(AddrError::Overflow)?;
    let guard_start = stack_start
        .checked_sub(guard_len)
        .ok_or(AddrError::Overflow)?;
    Ok(GuardedStack {
        guard: VaRange::new(guard_start, guard_len)?,
        stack: VaRange::new(stack_start, stack_len)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardSide {
    /// The guard sits directly below a stack: the stack overflowed.
    BelowStack,
    /// The guard sits directly above a stack: something ran past its top.
    AboveStack,
    /// A guard with no adjacent stack.
    Standalone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardHit {
    pub guard: RegionId,
    pub guard_range: VaRange,
    pub side: GuardSide,
    pub stack: Option<RegionId>,
}

/// Identifies whether `address` is inside a guard region, and what it guards.
pub fn identify<const N: usize>(map: &RegionMap<N>, address: u64) -> Option<GuardHit> {
    let guard = map.find(address).filter(|r| r.is_guard())?;
    fn is_stack(r: Option<&Region>) -> Option<&Region> {
        r.filter(|r| r.kind == RegionKind::Stack)
    }
    let above = is_stack(map.get(guard.range.end()));
    let below = guard
        .range
        .start()
        .checked_sub(1)
        .and_then(|a| is_stack(map.find(a)))
        .filter(|r| r.range.end() == guard.range.start());
    let (side, stack) = match (above, below) {
        (Some(s), _) => (GuardSide::BelowStack, Some(s.id)),
        (None, Some(s)) => (GuardSide::AboveStack, Some(s.id)),
        (None, None) => (GuardSide::Standalone, None),
    };
    Some(GuardHit {
        guard: guard.id,
        guard_range: guard.range,
        side,
        stack,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        permissions::Protection,
        region::{Backing, test_support::region},
    };
    use super::*;

    #[test]
    fn layout_places_guard_directly_below_and_checks_arithmetic() {
        let g = plan_guarded_stack(0x20000, 4, 2).unwrap();
        assert_eq!((g.guard.start(), g.guard.end()), (0x1e000, 0x20000));
        assert_eq!((g.stack.start(), g.stack.end()), (0x20000, 0x24000));
        assert_eq!(plan_guarded_stack(0x20000, 4, 0), Err(AddrError::Empty));
        assert_eq!(
            plan_guarded_stack(0x1000, 4, 2),
            Err(AddrError::Overflow),
            "guard would go below zero"
        );
        assert_eq!(
            plan_guarded_stack(0x1000, 4, 1),
            Err(AddrError::OutsideHalf),
            "guard would be the null page"
        );
        assert_eq!(
            plan_guarded_stack(0x2000, u64::MAX, 1),
            Err(AddrError::Overflow)
        );
    }

    #[test]
    fn identifies_stack_overflow_versus_standalone_guards() {
        let mut m = RegionMap::<8>::new();
        m.insert(region(
            1,
            0x1e000,
            2,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        ))
        .unwrap();
        m.insert(region(
            2,
            0x20000,
            4,
            Protection::RW,
            RegionKind::Stack,
            Backing::Demand,
        ))
        .unwrap();
        m.insert(region(
            3,
            0x24000,
            1,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        ))
        .unwrap();
        m.insert(region(
            4,
            0x40000,
            1,
            Protection::NONE,
            RegionKind::Guard,
            Backing::None,
        ))
        .unwrap();
        let low = identify(&m, 0x1f000).unwrap();
        assert_eq!(
            (low.side, low.stack.map(|i| i.get())),
            (GuardSide::BelowStack, Some(2))
        );
        let high = identify(&m, 0x24000).unwrap();
        assert_eq!(
            (high.side, high.stack.map(|i| i.get())),
            (GuardSide::AboveStack, Some(2))
        );
        let lone = identify(&m, 0x40fff).unwrap();
        assert_eq!((lone.side, lone.stack), (GuardSide::Standalone, None));
        assert_eq!(
            identify(&m, 0x20000),
            None,
            "the stack itself is not a guard"
        );
        assert_eq!(identify(&m, 0x99000), None);
    }
}
