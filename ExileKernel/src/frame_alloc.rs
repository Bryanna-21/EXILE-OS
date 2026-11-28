//! Fixed-capacity physical frame allocator.
//! Tracks ownership only; it never dereferences physical memory.
#[cfg(test)]
extern crate std;

const PAGE: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRange {
    pub start: u64,
    pub pages: u64,
}
impl FrameRange {
    pub fn new(start: u64, pages: u64) -> Result<Self, FrameError> {
        if start < PAGE || start % PAGE != 0 || pages == 0 {
            return Err(FrameError::InvalidRange);
        }
        let bytes = pages.checked_mul(PAGE).ok_or(FrameError::Overflow)?;
        start.checked_add(bytes).ok_or(FrameError::Overflow)?;
        Ok(Self { start, pages })
    }
    pub fn checked_end(self) -> Result<u64, FrameError> {
        self.start
            .checked_add(self.pages.checked_mul(PAGE).ok_or(FrameError::Overflow)?)
            .ok_or(FrameError::Overflow)
    }
    /// End-exclusive address. Ranges produced by this module are always valid.
    pub fn end(self) -> u64 {
        self.checked_end().unwrap_or(u64::MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    InvalidRange,
    Overflow,
    Capacity,
    OutOfMemory,
    UnknownAllocation,
    GenerationExhausted,
    InvariantViolation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameToken {
    pub start: u64,
    pub pages: u64,
    generation: u32,
}
impl FrameToken {
    pub const fn generation(self) -> u32 {
        self.generation
    }
    pub fn end(self) -> Result<u64, FrameError> {
        self.start
            .checked_add(self.pages.checked_mul(PAGE).ok_or(FrameError::Overflow)?)
            .ok_or(FrameError::Overflow)
    }
}

#[derive(Debug, Clone, Copy)]
struct Used {
    token: FrameToken,
}

/// `R` free-range slots and `A` simultaneously live allocation records.
/// First-fit allocation is deterministic and lowest-address-first.
#[derive(Clone)]
pub struct FrameAllocator<const R: usize, const A: usize> {
    free: [Option<FrameRange>; R],
    len: usize,
    used: [Option<Used>; A],
    next_generation: u32,
    generation_exhausted: bool,
    managed_pages: u64,
    allocated_pages: u64,
}

impl<const R: usize, const A: usize> FrameAllocator<R, A> {
    pub const fn new() -> Self {
        Self {
            free: [None; R],
            len: 0,
            used: [None; A],
            next_generation: 1,
            generation_exhausted: false,
            managed_pages: 0,
            allocated_pages: 0,
        }
    }

    pub fn add_range(&mut self, range: FrameRange) -> Result<(), FrameError> {
        let range = FrameRange::new(range.start, range.pages)?;
        let managed = self
            .managed_pages
            .checked_add(range.pages)
            .ok_or(FrameError::Overflow)?;
        if self.used.iter().flatten().any(|u| {
            let start = u.token.start;
            let end = u.token.end().unwrap_or(u64::MAX);
            range.start < end && start < range.end()
        }) {
            return Err(FrameError::InvalidRange);
        }
        // The insertion routine performs every validation and capacity check before
        // touching the array. No partially merged list can escape on error.
        self.insert_free_transactional(range)?;
        self.managed_pages = managed;
        Ok(())
    }

    fn insert_free_transactional(&mut self, range: FrameRange) -> Result<(), FrameError> {
        let mut start = range.start;
        let mut end = range.checked_end()?;

        // First reject every overlap against the original range. This pass is
        // intentionally separate from merging so a later overlap cannot follow
        // an earlier in-place removal.
        for old in self.free_ranges() {
            let old_end = old.checked_end()?;
            if start < old_end && old.start < end {
                return Err(FrameError::InvalidRange);
            }
        }

        // Merge adjacent neighbours, allowing both sides to coalesce.
        let mut changed = true;
        while changed {
            changed = false;
            for old in self.free_ranges() {
                let old_end = old.checked_end()?;
                if old_end == start {
                    start = old.start;
                    changed = true;
                } else if end == old.start {
                    end = old_end;
                    changed = true;
                }
            }
        }

        let span = end.checked_sub(start).ok_or(FrameError::Overflow)?;
        if span == 0 || span % PAGE != 0 {
            return Err(FrameError::InvalidRange);
        }
        let merged = FrameRange::new(start, span / PAGE)?;

        // Count the resulting entries before writing any state.
        let mut survivors = 0usize;
        for old in self.free_ranges() {
            let old_end = old.checked_end()?;
            let is_merged = old.start >= merged.start && old_end <= merged.end();
            if !is_merged {
                survivors += 1;
            }
        }
        if survivors >= R {
            return Err(FrameError::Capacity);
        }

        let mut next = [None; R];
        let mut out = 0usize;
        let mut inserted = false;
        for old in self.free_ranges() {
            let old_end = old.checked_end()?;
            if old.start >= merged.start && old_end <= merged.end() {
                continue;
            }
            if !inserted && merged.start < old.start {
                next[out] = Some(merged);
                out += 1;
                inserted = true;
            }
            next[out] = Some(old);
            out += 1;
        }
        if !inserted {
            next[out] = Some(merged);
            out += 1;
        }
        if out > R {
            return Err(FrameError::Capacity);
        }
        self.free = next;
        self.len = out;
        Ok(())
    }

    pub fn allocate(&mut self, pages: u64) -> Result<FrameToken, FrameError> {
        if pages == 0 {
            return Err(FrameError::InvalidRange);
        }
        if self.generation_exhausted {
            return Err(FrameError::GenerationExhausted);
        }
        let slot = self
            .used
            .iter()
            .position(Option::is_none)
            .ok_or(FrameError::Capacity)?;
        let index = self.free[..self.len]
            .iter()
            .position(|r| r.is_some_and(|r| r.pages >= pages))
            .ok_or(FrameError::OutOfMemory)?;
        let bytes = pages.checked_mul(PAGE).ok_or(FrameError::Overflow)?;
        let old = self.free[index].ok_or(FrameError::InvariantViolation)?;
        let new_start = old.start.checked_add(bytes).ok_or(FrameError::Overflow)?;
        let remain = old
            .pages
            .checked_sub(pages)
            .ok_or(FrameError::InvariantViolation)?;
        let allocated = self
            .allocated_pages
            .checked_add(pages)
            .ok_or(FrameError::Overflow)?;
        let token = FrameToken {
            start: old.start,
            pages,
            generation: self.next_generation,
        };

        // Commit only after all calculations and capacity checks have succeeded.
        if remain == 0 {
            self.free.copy_within(index + 1..self.len, index);
            self.len -= 1;
            self.free[self.len] = None;
        } else {
            self.free[index] = Some(FrameRange::new(new_start, remain)?);
        }
        self.used[slot] = Some(Used { token });
        self.allocated_pages = allocated;
        if self.next_generation == u32::MAX {
            self.generation_exhausted = true;
        } else {
            self.next_generation += 1;
        }
        Ok(token)
    }

    pub fn release(&mut self, token: FrameToken) -> Result<(), FrameError> {
        let index = self
            .used
            .iter()
            .position(|entry| entry.is_some_and(|u| u.token == token))
            .ok_or(FrameError::UnknownAllocation)?;
        let new_allocated = self
            .allocated_pages
            .checked_sub(token.pages)
            .ok_or(FrameError::InvariantViolation)?;
        let range = FrameRange::new(token.start, token.pages)?;
        // Build and validate the returned free list before dropping the ownership
        // record. A metadata failure leaves the allocation live and unchanged.
        self.insert_free_transactional(range)?;
        self.used[index] = None;
        self.allocated_pages = new_allocated;
        Ok(())
    }

    pub fn free_ranges(&self) -> impl Iterator<Item = FrameRange> + '_ {
        self.free[..self.len].iter().filter_map(|entry| *entry)
    }
    pub fn free_pages(&self) -> u64 {
        self.free_ranges()
            .fold(0u64, |sum, r| sum.saturating_add(r.pages))
    }
    pub const fn allocated_pages(&self) -> u64 {
        self.allocated_pages
    }
    pub const fn managed_pages(&self) -> u64 {
        self.managed_pages
    }
    pub fn allocation_count(&self) -> usize {
        self.used.iter().flatten().count()
    }
    pub fn free_range_count(&self) -> usize {
        self.len
    }

    /// Checks ordering, alignment, disjoint ownership and page conservation.
    pub fn audit(&self) -> Result<(), FrameError> {
        if self.len > R {
            return Err(FrameError::InvariantViolation);
        }
        let mut previous_end = None;
        let mut free_pages = 0u64;
        for range in self.free_ranges() {
            let end = range.checked_end()?;
            if range.start < PAGE || range.start % PAGE != 0 || range.pages == 0 {
                return Err(FrameError::InvariantViolation);
            }
            if previous_end.is_some_and(|p| range.start <= p) {
                return Err(FrameError::InvariantViolation);
            }
            previous_end = Some(end);
            free_pages = free_pages
                .checked_add(range.pages)
                .ok_or(FrameError::Overflow)?;
            for used in self.used.iter().flatten() {
                let used_end = used.token.end()?;
                if range.start < used_end && used.token.start < end {
                    return Err(FrameError::InvariantViolation);
                }
            }
        }
        let mut allocated = 0u64;
        for (i, left) in self.used.iter().enumerate() {
            let Some(left) = left else { continue };
            if left.token.pages == 0 || left.token.start < PAGE || left.token.start % PAGE != 0 {
                return Err(FrameError::InvariantViolation);
            }
            let left_end = left.token.end()?;
            allocated = allocated
                .checked_add(left.token.pages)
                .ok_or(FrameError::Overflow)?;
            for right in self.used.iter().skip(i + 1).flatten() {
                let right_end = right.token.end()?;
                if left.token.start < right_end && right.token.start < left_end {
                    return Err(FrameError::InvariantViolation);
                }
            }
        }
        if allocated != self.allocated_pages
            || free_pages.checked_add(allocated) != Some(self.managed_pages)
        {
            return Err(FrameError::InvariantViolation);
        }
        Ok(())
    }
    pub fn check_invariants(&self) -> Result<(), FrameError> {
        self.audit()
    }

    #[cfg(test)]
    fn set_next_generation_for_test(&mut self, generation: u32) {
        self.next_generation = generation;
        self.generation_exhausted = false;
    }
}

impl<const R: usize, const A: usize> Default for FrameAllocator<R, A> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn range(start: u64, pages: u64) -> FrameRange {
        FrameRange::new(start, pages).unwrap()
    }
    fn snapshot<const R: usize, const A: usize>(
        a: &FrameAllocator<R, A>,
    ) -> (Vec<FrameRange>, u64, u64, u64, usize) {
        (
            a.free_ranges().collect(),
            a.free_pages(),
            a.allocated_pages(),
            a.managed_pages(),
            a.allocation_count(),
        )
    }

    #[test]
    fn allocates_and_releases_single_and_contiguous_ranges() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(range(0x1000, 8)).unwrap();
        let x = a.allocate(3).unwrap();
        let y = a.allocate(2).unwrap();
        assert_eq!((x.start, x.pages), (0x1000, 3));
        assert_eq!((y.start, y.pages), (0x4000, 2));
        a.release(x).unwrap();
        a.release(y).unwrap();
        assert_eq!(a.free_ranges().collect::<Vec<_>>(), vec![range(0x1000, 8)]);
        assert_eq!(
            (a.free_pages(), a.allocated_pages(), a.managed_pages()),
            (8, 0, 8)
        );
        a.audit().unwrap();
    }

    #[test]
    fn adjacent_ranges_coalesce_and_overlaps_are_rejected() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(range(0x3000, 2)).unwrap();
        a.add_range(range(0x1000, 2)).unwrap();
        assert_eq!(a.free_ranges().collect::<Vec<_>>(), vec![range(0x1000, 4)]);
        let before = snapshot(&a);
        assert_eq!(a.add_range(range(0x2000, 2)), Err(FrameError::InvalidRange));
        assert_eq!(snapshot(&a), before);
    }

    #[test]
    fn failed_insert_is_transactional_even_if_it_would_touch_a_neighbour() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(range(0x1000, 2)).unwrap();
        a.add_range(range(0x5000, 2)).unwrap();
        let before = snapshot(&a);
        // Adjacent to the first range but overlaps the second. Must not merge first.
        assert_eq!(a.add_range(range(0x3000, 4)), Err(FrameError::InvalidRange));
        assert_eq!(snapshot(&a), before);
    }

    #[test]
    fn failed_release_preserves_live_token_and_allocator_state() {
        let mut a = FrameAllocator::<1, 2>::new();
        a.add_range(range(0x1000, 5)).unwrap();
        let first = a.allocate(1).unwrap();
        let second = a.allocate(1).unwrap();
        let before = snapshot(&a);
        assert_eq!(a.release(first), Err(FrameError::Capacity));
        assert_eq!(snapshot(&a), before);
        assert_eq!(a.allocation_count(), 2);
        a.release(second).unwrap(); // merges with the tail
        a.release(first).unwrap(); // now merges with the expanded range
        assert_eq!(a.free_pages(), 5);
        a.audit().unwrap();
    }

    #[test]
    fn rejects_double_release_and_stale_tokens_after_reallocation() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(range(0x1000, 1)).unwrap();
        let first = a.allocate(1).unwrap();
        a.release(first).unwrap();
        assert_eq!(a.release(first), Err(FrameError::UnknownAllocation));
        let second = a.allocate(1).unwrap();
        assert_ne!(first.generation(), second.generation());
        assert_eq!(a.release(first), Err(FrameError::UnknownAllocation));
    }

    #[test]
    fn generation_exhaustion_never_wraps_or_reuses_a_token_generation() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(range(0x1000, 2)).unwrap();
        a.set_next_generation_for_test(u32::MAX);
        let last = a.allocate(1).unwrap();
        assert_eq!(last.generation(), u32::MAX);
        let before = snapshot(&a);
        assert_eq!(a.allocate(1), Err(FrameError::GenerationExhausted));
        assert_eq!(snapshot(&a), before);
        a.release(last).unwrap();
        assert_eq!(a.allocate(1), Err(FrameError::GenerationExhausted));
        a.audit().unwrap();
    }

    #[test]
    fn rejects_zero_pages_and_checked_address_overflow() {
        assert_eq!(FrameRange::new(0x1000, u64::MAX), Err(FrameError::Overflow));
        assert_eq!(FrameRange::new(0x1000, 0), Err(FrameError::InvalidRange));
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(range(0x1000, 1)).unwrap();
        let before = snapshot(&a);
        assert_eq!(a.allocate(0), Err(FrameError::InvalidRange));
        assert_eq!(snapshot(&a), before);
    }

    #[test]
    fn metadata_exhaustion_is_transactional() {
        let mut a = FrameAllocator::<1, 1>::new();
        a.add_range(range(0x1000, 1)).unwrap();
        let token = a.allocate(1).unwrap();
        assert_eq!(a.allocate(1), Err(FrameError::Capacity));
        a.release(token).unwrap();
        a.audit().unwrap();

        let mut b = FrameAllocator::<1, 2>::new();
        b.add_range(range(0x1000, 1)).unwrap();
        b.add_range(range(0x3000, 1)).unwrap_err(); // no free-range slot
        assert_eq!((b.free_pages(), b.managed_pages()), (1, 1));
    }

    #[test]
    fn repeated_cycles_keep_accounting_and_invariants() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(range(0x1000, 16)).unwrap();
        for i in 0..128 {
            let pages = (i % 4 + 1) as u64;
            let token = a.allocate(pages).unwrap();
            a.audit().unwrap();
            a.release(token).unwrap();
            a.audit().unwrap();
        }
        assert_eq!(a.free_pages(), 16);
        assert_eq!(a.allocated_pages(), 0);
    }

    #[test]
    fn first_fit_is_lowest_address_and_deterministic() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(range(0x9000, 2)).unwrap();
        a.add_range(range(0x1000, 2)).unwrap();
        assert_eq!(a.allocate(1).unwrap().start, 0x1000);
        assert_eq!(a.allocate(1).unwrap().start, 0x2000);
        a.audit().unwrap();
    }
}
