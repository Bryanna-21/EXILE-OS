//! Deferred invalidation bookkeeping for a page-table root that is not active.
//!
//! This type deliberately does not implement the existing `TlbInvalidator` trait:
//! doing so could make callers mistake bookkeeping for completed hardware invalidation.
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

    pub fn defer_page(&mut self, virtual_address: u64) {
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
}
