//! Page-table allocation budgeting (F4).
//!
//! The VM allocates intermediate tables itself (through its `FrameSource`) and rolls
//! back if an allocation fails mid-operation. F4 adds a *pre-flight*: it computes
//! exactly how many new tables a range needs and refuses with a clear error before any
//! page is touched, so the common failure (out of table budget) never reaches the
//! rollback path. The count is exact because F3 allocates one table per missing level.
use super::{
    canonical::VaRange,
    table_walk::{self, WalkError},
};
use crate::e3::vm::{
    backend::PageTableMemory, frame_source::FrameSource, geometry::HUGE_2M, space::PageTableVm,
    tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaError {
    Exceeded {
        needed: usize,
        available: usize,
    },
    Walk(WalkError),
    /// The range overlaps a 2 MiB leaf, so no 4 KiB table can be created there.
    HugeLeafInTheWay,
}

impl From<WalkError> for QuotaError {
    fn from(e: WalkError) -> Self {
        Self::Walk(e)
    }
}

/// Upper bound on live page tables for one address space (root included).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableQuota {
    limit: usize,
}

impl TableQuota {
    pub const fn new(limit: usize) -> Self {
        Self { limit }
    }
    pub const fn limit(&self) -> usize {
        self.limit
    }
    pub fn available(&self, live: usize) -> usize {
        self.limit.saturating_sub(live)
    }
    pub fn check(&self, live: usize, needed: usize) -> Result<(), QuotaError> {
        let available = self.available(live);
        if needed > available {
            Err(QuotaError::Exceeded { needed, available })
        } else {
            Ok(())
        }
    }
}

/// Number of new tables needed to map every page of `range` with 4 KiB leaves.
/// Stops early once the count exceeds `cap` (the caller only needs to know that).
pub fn tables_needed<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
    range: VaRange,
    cap: usize,
) -> Result<usize, QuotaError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let mut needed = 0usize;
    let mut cursor = range.start();
    let (mut last_pdpt, mut last_pd) = (None, None);
    while cursor < range.end() {
        let t = table_walk::trace(vm, cursor)?;
        if matches!(
            t.step(2).map(|s| s.kind),
            Some(super::page_table_entry::PteKind::Huge2m { .. })
        ) {
            return Err(QuotaError::HugeLeafInTheWay);
        }
        // One table per missing level; a prefix shared by consecutive chunks is
        // counted once because a missing parent stays missing until mapped.
        let pdpt_prefix = cursor >> 39;
        let pd_prefix = cursor >> 30;
        if !t.has_table_below(4) && last_pdpt != Some(pdpt_prefix) {
            needed += 1;
        }
        if !t.has_table_below(3) && last_pd != Some(pd_prefix) {
            needed += 1;
        }
        if !t.has_table_below(2) {
            needed += 1;
        }
        last_pdpt = Some(pdpt_prefix);
        last_pd = Some(pd_prefix);
        if needed > cap {
            return Ok(needed);
        }
        // Next 2 MiB chunk (PT granularity), without overflowing.
        cursor = match (cursor & !(HUGE_2M - 1)).checked_add(HUGE_2M) {
            Some(next) => next,
            None => break,
        };
    }
    Ok(needed)
}

/// Pre-flight: fails with `Exceeded` when mapping `range` would pass `quota`.
pub fn preflight<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
    quota: &TableQuota,
    range: VaRange,
) -> Result<usize, QuotaError>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    let live = table_walk::census(vm)?.tables;
    let cap = quota.available(live);
    let needed = tables_needed(vm, range, cap)?;
    quota.check(live, needed)?;
    Ok(needed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_arithmetic_saturates_instead_of_underflowing() {
        let q = TableQuota::new(4);
        assert_eq!(q.available(3), 1);
        assert_eq!(q.available(9), 0);
        assert!(q.check(3, 1).is_ok());
        assert_eq!(
            q.check(3, 2),
            Err(QuotaError::Exceeded {
                needed: 2,
                available: 1
            })
        );
        assert_eq!(q.check(9, 0), Ok(()));
    }
}
