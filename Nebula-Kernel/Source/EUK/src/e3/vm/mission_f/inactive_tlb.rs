//! Deferred invalidation bookkeeping for a page-table root that is not active.
//!
//! `DeferredTlb` itself deliberately does not implement the existing `TlbInvalidator`
//! trait: doing so could make callers mistake bookkeeping for completed hardware
//! invalidation. The separate, explicitly named `InactiveRootTlb` adapter below exists
//! only so a `PageTableVm` that is *not* loaded in CR3 can satisfy the trait without
//! executing any invalidation instruction: it records the request and reports success
//! of the *recording*, which is the correct and complete obligation for an inactive root.
use super::super::tlb::{TlbError, TlbInvalidator};
const PAGE_MASK: u64 = 4095;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredTlbSnapshot {
    pub pages_pending: usize,
    pub full_flush_pending: bool,
    pub overflowed: bool,
}

pub struct DeferredTlb<const N: usize> {
    pages: [Option<u64>; N],
    len: usize,
    full_flush: bool,
    overflowed: bool,
}

impl<const N: usize> DeferredTlb<N> {
    pub const fn new() -> Self {
        Self {
            pages: [None; N],
            len: 0,
            full_flush: false,
            overflowed: false,
        }
    }

    /// True when a future activation protocol is obliged to invalidate the page that
    /// contains `virtual_address`: a full flush is pending (which includes the
    /// overflow case) or that page was recorded. This is how callers prove no
    /// changed translation can be forgotten.
    pub fn covers(&self, virtual_address: u64) -> bool {
        let page = virtual_address & !(PAGE_MASK);
        self.full_flush || self.pages[..self.len].contains(&Some(page))
    }

    pub fn defer_page(&mut self, virtual_address: u64) {
        // Record the page, not the byte address, so every address of a page coalesces.
        let virtual_address = virtual_address & !(PAGE_MASK);
        if self.full_flush
            || self.pages[..self.len]
                .iter()
                .any(|p| *p == Some(virtual_address))
        {
            return;
        }
        if self.len == N {
            self.full_flush = true;
            self.len = 0;
            self.pages.fill(None);
            self.overflowed = true;
            return;
        }
        self.pages[self.len] = Some(virtual_address);
        self.len += 1;
    }

    pub fn defer_full_flush(&mut self) {
        self.full_flush = true;
        self.len = 0;
        self.pages.fill(None);
    }

    pub const fn snapshot(&self) -> DeferredTlbSnapshot {
        DeferredTlbSnapshot {
            pages_pending: self.len,
            full_flush_pending: self.full_flush,
            overflowed: self.overflowed,
        }
    }

    /// Clear bookkeeping only after a separate, authorized activation/switch protocol
    /// has actually completed the required invalidation. Mission F does not call this.
    pub fn acknowledge_external_flush(&mut self) {
        self.len = 0;
        self.pages.fill(None);
        self.full_flush = false;
        self.overflowed = false;
    }
}

impl<const N: usize> Default for DeferredTlb<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// `TlbInvalidator` for a root that is not loaded in CR3 on any CPU.
///
/// No translation of an inactive root can be cached by a CPU that never loaded it,
/// so the only obligation is to remember what a *future* activation protocol must
/// flush. This adapter never executes `invlpg`, never reads or writes CR3, and
/// provides no cross-CPU shootdown. `Ok(())` means "recorded", not "flushed".
pub struct InactiveRootTlb<const N: usize> {
    deferred: DeferredTlb<N>,
}

impl<const N: usize> InactiveRootTlb<N> {
    pub const fn new() -> Self {
        Self {
            deferred: DeferredTlb::new(),
        }
    }
    pub const fn snapshot(&self) -> DeferredTlbSnapshot {
        self.deferred.snapshot()
    }
    /// See `DeferredTlb::covers`.
    pub fn covers(&self, virtual_address: u64) -> bool {
        self.deferred.covers(virtual_address)
    }
    pub fn deferred(&self) -> &DeferredTlb<N> {
        &self.deferred
    }
    /// See `DeferredTlb::acknowledge_external_flush`.
    pub fn acknowledge_external_flush(&mut self) {
        self.deferred.acknowledge_external_flush();
    }
}

impl<const N: usize> Default for InactiveRootTlb<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> TlbInvalidator for InactiveRootTlb<N> {
    fn invalidate_page(&mut self, virtual_address: u64) -> Result<(), TlbError> {
        self.deferred.defer_page(virtual_address);
        Ok(())
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        self.deferred.defer_full_flush();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_pages_are_coalesced_and_overflow_becomes_full_flush() {
        let mut tlb = DeferredTlb::<2>::new();
        tlb.defer_page(0x1000);
        tlb.defer_page(0x1000);
        tlb.defer_page(0x2000);
        assert_eq!(tlb.snapshot().pages_pending, 2);
        tlb.defer_page(0x3000);
        let state = tlb.snapshot();
        assert_eq!(state.pages_pending, 0);
        assert!(state.full_flush_pending);
        assert!(state.overflowed);
    }

    #[test]
    fn full_flush_discards_page_list() {
        let mut tlb = DeferredTlb::<4>::new();
        tlb.defer_page(0x4000);
        tlb.defer_full_flush();
        assert_eq!(tlb.snapshot().pages_pending, 0);
        assert!(tlb.snapshot().full_flush_pending);
    }

    #[test]
    fn inactive_root_adapter_records_requests_and_acknowledges_only_on_demand() {
        let mut t = InactiveRootTlb::<2>::new();
        t.invalidate_page(0x1000).unwrap();
        t.invalidate_page(0x1000).unwrap();
        t.invalidate_page(0x2000).unwrap();
        assert_eq!(t.snapshot().pages_pending, 2);
        t.invalidate_all().unwrap();
        let s = t.snapshot();
        assert!(s.full_flush_pending);
        assert_eq!(s.pages_pending, 0);
        t.acknowledge_external_flush();
        let s = t.snapshot();
        assert!(!s.full_flush_pending && s.pages_pending == 0 && !s.overflowed);
    }

    #[test]
    fn coverage_is_per_page_and_full_flush_covers_everything() {
        let mut t = DeferredTlb::<2>::new();
        assert!(!t.covers(0x4000), "nothing recorded yet");
        t.defer_page(0x4abc);
        assert!(
            t.covers(0x4000) && t.covers(0x4fff),
            "any address of the page"
        );
        assert!(
            !t.covers(0x5000) && !t.covers(0x3fff),
            "neighbours are not covered"
        );
        t.defer_page(0x4000);
        t.defer_page(0x4123);
        assert_eq!(
            t.snapshot().pages_pending,
            1,
            "byte addresses of one page coalesce"
        );
        let high = 0xffff_8000_0010_0000u64;
        t.defer_page(high);
        assert!(t.covers(high) && t.covers(0x4000));
        assert!(!t.covers(0x7000_0000));
        t.defer_full_flush();
        assert!(
            t.covers(0) && t.covers(u64::MAX),
            "a full flush covers every address"
        );
        t.acknowledge_external_flush();
        assert!(
            !t.covers(0x4000) && !t.covers(high),
            "acknowledged state covers nothing"
        );
    }

    #[test]
    fn overflow_degrades_to_full_coverage_never_to_lost_pages() {
        let mut t = DeferredTlb::<2>::new();
        for p in [0x1000u64, 0x2000, 0x3000, 0x4000] {
            t.defer_page(p);
        }
        let s = t.snapshot();
        assert!(s.overflowed && s.full_flush_pending);
        for p in [0x1000u64, 0x2000, 0x3000, 0x4000, 0x9999_9000] {
            assert!(t.covers(p), "{p:#x} must still be covered after overflow");
        }
    }
}
