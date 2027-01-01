//! Fixed-capacity physical frame allocator (H1 hardening).
//!
//! The allocator owns only page-aligned ranges explicitly transferred to it by
//! `phys_handoff`. It never dereferences physical addresses and never infers that
//! an unreported address is RAM. Free ranges and live allocation records are
//! bounded by `R` and `A`; every range insertion, allocation and release is
//! transactional. The caller must serialize `&mut FrameAllocator` access. This
//! implementation does not claim SMP-safe interior synchronization.
//!
//! Allocation policy: deterministic, address-ordered, metadata-aware first fit.
//! Tokens prove that a release matches a live allocation record and generation;
//! they do not revoke or detect arbitrary stale raw physical pointers.
#[cfg(test)]
extern crate std;

use core::sync::atomic::{AtomicU64, Ordering};

const PAGE: u64 = 4096;
const MAX_ALIGN: u64 = 1 << 30;
static NEXT_OWNER_ID: AtomicU64 = AtomicU64::new(1);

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

    /// End-exclusive address. Values constructed through `new` are valid.
    /// Public fields are retained for compatibility, so callers handling an
    /// externally constructed value should prefer `checked_end`.
    pub fn end(self) -> u64 {
        self.checked_end().unwrap_or(u64::MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    InvalidRange,
    InvalidAlignment,
    Overflow,
    Capacity,
    OutOfMemory,
    UnknownAllocation,
    GenerationExhausted,
    OwnerIdExhausted,
    InventoryAlreadySet,
    InvariantViolation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameToken {
    pub start: u64,
    pub pages: u64,
    generation: u32,
    owner_id: u64,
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

/// Snapshot of frame ownership and allocator activity. Event counters saturate
/// rather than wrapping after an unrepresentable number of operations.
///
/// `eligible_frames` is the complete set of usable frames represented by this
/// handoff: frames managed here plus frames allocated by the early allocator
/// before handoff. Reserved and unusable counts are whole frames only. Partial
/// boundary frames are deliberately not classified as available.
/// `metadata_limited_frames` is zero in every successfully initialized
/// allocator: handoff is all-or-nothing. If metadata cannot represent the full
/// free-range set, handoff reports the exact rejected frame count and publishes
/// none of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameStats {
    pub eligible_frames: u64,
    pub allocated_frames: u64,
    pub available_frames: u64,
    pub reserved_frames: u64,
    pub unusable_frames: u64,
    pub metadata_limited_frames: u64,
    pub allocation_attempts: u64,
    pub failed_allocations: u64,
    pub successful_allocations: u64,
    pub successful_releases: u64,
    pub metadata_capacity_failures: u64,
}

/// `R` free-range slots and `A` simultaneously live allocation records.
pub struct FrameAllocator<const R: usize, const A: usize> {
    free: [Option<FrameRange>; R],
    len: usize,
    used: [Option<Used>; A],
    next_generation: u32,
    generation_exhausted: bool,
    owner_id: u64,
    managed_pages: u64,
    allocated_pages: u64,
    reserved_pages: u64,
    unusable_pages: u64,
    pre_handoff_allocated_pages: u64,
    inventory_set: bool,
    allocation_attempts: u64,
    failed_allocations: u64,
    successful_allocations: u64,
    successful_releases: u64,
    metadata_capacity_failures: u64,
}

impl<const R: usize, const A: usize> FrameAllocator<R, A> {
    #[allow(dead_code)]
    pub(crate) fn staged_copy(&self) -> Self {
        Self {
            free: self.free,
            len: self.len,
            used: self.used,
            next_generation: self.next_generation,
            generation_exhausted: self.generation_exhausted,
            owner_id: self.owner_id,
            managed_pages: self.managed_pages,
            allocated_pages: self.allocated_pages,
            reserved_pages: self.reserved_pages,
            unusable_pages: self.unusable_pages,
            pre_handoff_allocated_pages: self.pre_handoff_allocated_pages,
            inventory_set: self.inventory_set,
            allocation_attempts: self.allocation_attempts,
            failed_allocations: self.failed_allocations,
            successful_allocations: self.successful_allocations,
            successful_releases: self.successful_releases,
            metadata_capacity_failures: self.metadata_capacity_failures,
        }
    }

    pub const fn new() -> Self {
        Self {
            free: [None; R],
            len: 0,
            used: [None; A],
            next_generation: 1,
            generation_exhausted: false,
            owner_id: 0,
            managed_pages: 0,
            allocated_pages: 0,
            reserved_pages: 0,
            unusable_pages: 0,
            pre_handoff_allocated_pages: 0,
            inventory_set: false,
            allocation_attempts: 0,
            failed_allocations: 0,
            successful_allocations: 0,
            successful_releases: 0,
            metadata_capacity_failures: 0,
        }
    }

    /// Adds a trusted, page-aligned range. Production callers should use the
    /// atomic `phys_handoff` receiver rather than feeding firmware ranges here.
    pub fn add_range(&mut self, range: FrameRange) -> Result<(), FrameError> {
        let range = FrameRange::new(range.start, range.pages)?;
        let managed = self
            .managed_pages
            .checked_add(range.pages)
            .ok_or(FrameError::Overflow)?;
        self.reserved_pages
            .checked_add(self.unusable_pages)
            .and_then(|v| v.checked_add(self.pre_handoff_allocated_pages))
            .and_then(|v| v.checked_add(managed))
            .ok_or(FrameError::Overflow)?;
        let end = range.checked_end()?;
        if self.used.iter().flatten().any(|u| {
            u.token
                .end()
                .is_ok_and(|used_end| range.start < used_end && u.token.start < end)
        }) {
            return Err(FrameError::InvalidRange);
        }
        if let Err(error) = self.insert_free_transactional(range) {
            if error == FrameError::Capacity {
                self.metadata_capacity_failures = self.metadata_capacity_failures.saturating_add(1);
            }
            return Err(error);
        }
        self.managed_pages = managed;
        Ok(())
    }

    /// Sets counts derived from the same validated memory-map/early-allocator
    /// handoff. It is one-shot and only accepted before any allocation. These
    /// are accounting categories; reserved/unusable addresses are never inserted
    /// into the free list.
    #[allow(dead_code)]
    pub(crate) fn set_handoff_inventory(
        &mut self,
        reserved_pages: u64,
        unusable_pages: u64,
        pre_handoff_allocated_pages: u64,
    ) -> Result<(), FrameError> {
        if self.inventory_set || self.allocated_pages != 0 || self.successful_allocations != 0 {
            return Err(FrameError::InventoryAlreadySet);
        }
        reserved_pages
            .checked_add(unusable_pages)
            .and_then(|v| v.checked_add(pre_handoff_allocated_pages))
            .and_then(|v| v.checked_add(self.managed_pages))
            .ok_or(FrameError::Overflow)?;
        self.reserved_pages = reserved_pages;
        self.unusable_pages = unusable_pages;
        self.pre_handoff_allocated_pages = pre_handoff_allocated_pages;
        self.inventory_set = true;
        Ok(())
    }

    fn insert_free_transactional(&mut self, range: FrameRange) -> Result<(), FrameError> {
        let mut start = range.start;
        let mut end = range.checked_end()?;

        // Reject overlap against the original list before attempting coalescing.
        for old in self.free_ranges() {
            let old_end = old.checked_end()?;
            if start < old_end && old.start < end {
                return Err(FrameError::InvalidRange);
            }
        }

        // Merge any adjacent neighbours, including a chain on both sides.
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
        let bytes = end.checked_sub(start).ok_or(FrameError::Overflow)?;
        if bytes == 0 || bytes % PAGE != 0 {
            return Err(FrameError::InvalidRange);
        }
        let merged = FrameRange::new(start, bytes / PAGE)?;

        let mut survivors = 0usize;
        for old in self.free_ranges() {
            let old_end = old.checked_end()?;
            if !(old.start >= merged.start && old_end <= merged.checked_end()?) {
                survivors += 1;
            }
        }
        if survivors >= R {
            return Err(FrameError::Capacity);
        }

        let merged_end = merged.checked_end()?;
        let mut next = [None; R];
        let mut out = 0usize;
        let mut inserted = false;
        for old in self.free_ranges() {
            let old_end = old.checked_end()?;
            if old.start >= merged.start && old_end <= merged_end {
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

    /// Allocates contiguous frames with the architecture's minimum page
    /// alignment. This preserves the original API.
    pub fn allocate(&mut self, pages: u64) -> Result<FrameToken, FrameError> {
        self.allocate_aligned(pages, PAGE)
    }

    /// Allocates `pages` contiguous frames whose physical start is aligned to
    /// `alignment` bytes. Alignment must be a power of two no greater than 1 GiB;
    /// values below one page are promoted to page alignment.
    pub fn allocate_aligned(
        &mut self,
        pages: u64,
        alignment: u64,
    ) -> Result<FrameToken, FrameError> {
        self.allocate_with_limit(pages, alignment, u64::MAX)
    }

    /// Allocates contiguous frames with the complete allocation below an
    /// inclusive physical-address ceiling. This is required by DMA devices
    /// whose address width is narrower than the platform physical address.
    pub fn allocate_bounded(
        &mut self,
        pages: u64,
        alignment: u64,
        max_address: u64,
    ) -> Result<FrameToken, FrameError> {
        self.allocate_with_limit(pages, alignment, max_address)
    }

    fn allocate_with_limit(
        &mut self,
        pages: u64,
        alignment: u64,
        max_address: u64,
    ) -> Result<FrameToken, FrameError> {
        self.allocation_attempts = self.allocation_attempts.saturating_add(1);
        let result = self.allocate_inner(pages, alignment, max_address);
        match result {
            Ok(token) => {
                self.successful_allocations = self.successful_allocations.saturating_add(1);
                Ok(token)
            }
            Err(error) => {
                self.failed_allocations = self.failed_allocations.saturating_add(1);
                if error == FrameError::Capacity {
                    self.metadata_capacity_failures =
                        self.metadata_capacity_failures.saturating_add(1);
                }
                Err(error)
            }
        }
    }

    fn allocate_inner(
        &mut self,
        pages: u64,
        alignment: u64,
        max_address: u64,
    ) -> Result<FrameToken, FrameError> {
        if pages == 0 {
            return Err(FrameError::InvalidRange);
        }
        if !alignment.is_power_of_two() || alignment > MAX_ALIGN {
            return Err(FrameError::InvalidAlignment);
        }
        if self.generation_exhausted {
            return Err(FrameError::GenerationExhausted);
        }
        let bytes = pages.checked_mul(PAGE).ok_or(FrameError::Overflow)?;
        let align = alignment.max(PAGE);
        let mask = align - 1;
        let mut metadata_blocked = false;
        let mut arithmetic_overflow = false;

        for index in 0..self.len {
            let old = self.free[index].ok_or(FrameError::InvariantViolation)?;
            let old_end = old.checked_end()?;
            let Some(aligned_start) = old.start.checked_add(mask).map(|v| v & !mask) else {
                arithmetic_overflow = true;
                continue;
            };
            let Some(allocated_end) = aligned_start.checked_add(bytes) else {
                arithmetic_overflow = true;
                continue;
            };
            if aligned_start < old.start || allocated_end > old_end {
                continue;
            }
            // max_address is inclusive; allocated_end is exclusive.
            if allocated_end == 0 || allocated_end - 1 > max_address {
                continue;
            }
            let prefix_bytes = aligned_start - old.start;
            let suffix_bytes = old_end - allocated_end;
            let prefix = if prefix_bytes == 0 {
                None
            } else {
                Some(FrameRange::new(old.start, prefix_bytes / PAGE)?)
            };
            let suffix = if suffix_bytes == 0 {
                None
            } else {
                Some(FrameRange::new(allocated_end, suffix_bytes / PAGE)?)
            };
            let replacements =
                (if prefix.is_some() { 1 } else { 0 }) + (if suffix.is_some() { 1 } else { 0 });
            let new_len = self.len - 1 + replacements;
            if new_len > R {
                metadata_blocked = true;
                continue;
            }
            let slot = match self.used.iter().position(Option::is_none) {
                Some(slot) => slot,
                None => return Err(FrameError::Capacity),
            };
            let allocated_pages = self
                .allocated_pages
                .checked_add(pages)
                .ok_or(FrameError::Overflow)?;
            let owner_id = if self.owner_id == 0 {
                let mut next = NEXT_OWNER_ID.load(Ordering::Relaxed);
                loop {
                    let Some(updated) = next.checked_add(1) else {
                        return Err(FrameError::OwnerIdExhausted);
                    };
                    match NEXT_OWNER_ID.compare_exchange(
                        next,
                        updated,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(old) => break old,
                        Err(actual) => next = actual,
                    }
                }
            } else {
                self.owner_id
            };
            let token = FrameToken {
                start: aligned_start,
                pages,
                generation: self.next_generation,
                owner_id,
            };

            // Commit the free-list split only after every fallible calculation.
            self.owner_id = owner_id;
            match (prefix, suffix) {
                (Some(left), Some(right)) => {
                    self.free.copy_within(index + 1..self.len, index + 2);
                    self.free[index] = Some(left);
                    self.free[index + 1] = Some(right);
                    self.len += 1;
                }
                (Some(left), None) => self.free[index] = Some(left),
                (None, Some(right)) => self.free[index] = Some(right),
                (None, None) => {
                    self.free.copy_within(index + 1..self.len, index);
                    self.len -= 1;
                    self.free[self.len] = None;
                }
            }
            self.used[slot] = Some(Used { token });
            self.allocated_pages = allocated_pages;
            if self.next_generation == u32::MAX {
                self.generation_exhausted = true;
            } else {
                self.next_generation += 1;
            }
            return Ok(token);
        }
        if metadata_blocked {
            Err(FrameError::Capacity)
        } else if arithmetic_overflow {
            Err(FrameError::Overflow)
        } else {
            Err(FrameError::OutOfMemory)
        }
    }

    /// Releases exactly the allocation represented by `token`. The token is an
    /// ownership record, not a capability over arbitrary physical addresses.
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
        // If metadata cannot represent the returned range, keep the token live.
        if let Err(error) = self.insert_free_transactional(range) {
            if error == FrameError::Capacity {
                self.metadata_capacity_failures =
                    self.metadata_capacity_failures.saturating_add(1);
            }
            return Err(error);
        }
        self.used[index] = None;
        self.allocated_pages = new_allocated;
        self.successful_releases = self.successful_releases.saturating_add(1);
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

    pub fn stats(&self) -> FrameStats {
        FrameStats {
            eligible_frames: self
                .managed_pages
                .saturating_add(self.pre_handoff_allocated_pages),
            allocated_frames: self
                .allocated_pages
                .saturating_add(self.pre_handoff_allocated_pages),
            available_frames: self.free_pages(),
            reserved_frames: self.reserved_pages,
            unusable_frames: self.unusable_pages,
            metadata_limited_frames: 0,
            allocation_attempts: self.allocation_attempts,
            failed_allocations: self.failed_allocations,
            successful_allocations: self.successful_allocations,
            successful_releases: self.successful_releases,
            metadata_capacity_failures: self.metadata_capacity_failures,
        }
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
            if left.token.pages == 0
                || left.token.start < PAGE
                || left.token.start % PAGE != 0
                || self.owner_id == 0
                || left.token.owner_id != self.owner_id
            {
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
        let stats = self.stats();
        if allocated != self.allocated_pages
            || free_pages.checked_add(allocated) != Some(self.managed_pages)
            || self
                .reserved_pages
                .checked_add(self.unusable_pages)
                .and_then(|v| v.checked_add(self.pre_handoff_allocated_pages))
                .and_then(|v| v.checked_add(self.managed_pages))
                .is_none()
            || (!self.inventory_set
                && (self.reserved_pages != 0
                    || self.unusable_pages != 0
                    || self.pre_handoff_allocated_pages != 0))
            || stats.available_frames != free_pages
            || stats.available_frames.checked_add(stats.allocated_frames)
                != Some(stats.eligible_frames)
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

    fn r(start: u64, pages: u64) -> FrameRange {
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
    fn bounded_allocations_never_cross_inclusive_address_ceiling() {
        let mut allocator = FrameAllocator::<4, 4>::new();
        allocator.add_range(r(0x1000, 8)).unwrap();

        let token = allocator.allocate_bounded(2, PAGE, 0x3fff).unwrap();
        assert_eq!(token.start, 0x1000);
        assert_eq!(token.end().unwrap(), 0x3000);
        assert_eq!(
            allocator.allocate_bounded(2, PAGE, 0x2fff),
            Err(FrameError::OutOfMemory)
        );
        allocator.audit().unwrap();

        allocator.release(token).unwrap();
        let aligned = allocator.allocate_bounded(1, 0x4000, 0x4fff).unwrap();
        assert_eq!(aligned.start, 0x4000);
        assert_eq!(aligned.end().unwrap(), 0x5000);
        allocator.audit().unwrap();
    }

    #[test]
    fn allocates_single_and_multiple_contiguous_frames() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(r(0x1000, 8)).unwrap();
        let one = a.allocate(1).unwrap();
        let many = a.allocate(3).unwrap();
        assert_eq!((one.start, one.pages), (0x1000, 1));
        assert_eq!((many.start, many.pages), (0x2000, 3));
        a.audit().unwrap();
    }

    #[test]
    fn allocates_until_exhaustion_without_corrupting_state() {
        let mut a = FrameAllocator::<2, 4>::new();
        a.add_range(r(0x1000, 2)).unwrap();
        a.allocate(1).unwrap();
        a.allocate(1).unwrap();
        let before = snapshot(&a);
        assert_eq!(a.allocate(1), Err(FrameError::OutOfMemory));
        assert_eq!(snapshot(&a), before);
        assert_eq!(a.stats().failed_allocations, 1);
        a.audit().unwrap();
    }

    #[test]
    fn aligned_allocation_splits_both_sides_and_preserves_prefix() {
        let mut a = FrameAllocator::<4, 2>::new();
        a.add_range(r(0x1000, 16)).unwrap();
        let token = a.allocate_aligned(2, 0x8000).unwrap();
        assert_eq!(token.start, 0x8000);
        assert_eq!(
            a.free_ranges().collect::<Vec<_>>(),
            vec![r(0x1000, 7), r(0xa000, 7)]
        );
        a.release(token).unwrap();
        assert_eq!(a.free_ranges().collect::<Vec<_>>(), vec![r(0x1000, 16)]);
    }

    #[test]
    fn rejects_invalid_alignment_and_overflow() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(r(0x1000, 4)).unwrap();
        assert_eq!(a.allocate_aligned(1, 3), Err(FrameError::InvalidAlignment));
        assert_eq!(
            a.allocate_aligned(1, MAX_ALIGN * 2),
            Err(FrameError::InvalidAlignment)
        );
        assert_eq!(a.allocate(u64::MAX), Err(FrameError::Overflow));
        a.audit().unwrap();
    }

    #[test]
    fn release_reuses_frames_and_coalesces_both_neighbours() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(r(0x1000, 8)).unwrap();
        let x = a.allocate(2).unwrap();
        let y = a.allocate(2).unwrap();
        a.release(x).unwrap();
        a.release(y).unwrap();
        assert_eq!(a.free_ranges().collect::<Vec<_>>(), vec![r(0x1000, 8)]);
        assert_eq!(a.stats().successful_releases, 2);
        a.audit().unwrap();
    }

    #[test]
    fn rejects_double_free_invalid_frame_and_stale_token() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(r(0x1000, 1)).unwrap();
        let token = a.allocate(1).unwrap();
        a.release(token).unwrap();
        assert_eq!(a.release(token), Err(FrameError::UnknownAllocation));
        let next = a.allocate(1).unwrap();
        assert_ne!(token.generation(), next.generation());
        assert_eq!(a.release(token), Err(FrameError::UnknownAllocation));
        assert_eq!(
            a.release(FrameToken {
                start: 0x9000,
                pages: 1,
                generation: 99,
                owner_id: u64::MAX,
            }),
            Err(FrameError::UnknownAllocation)
        );
    }

    #[test]
    fn rejects_reserved_or_unusable_ranges_from_free_list() {
        // A trusted handoff inserts only eligible ranges. Exclusions are accounting
        // categories and are never inserted as allocatable ranges.
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(r(0x1000, 2)).unwrap();
        a.set_handoff_inventory(3, 4, 0).unwrap();
        let x = a.allocate(2).unwrap();
        assert_eq!(x.start, 0x1000);
        assert_eq!(a.allocate(1), Err(FrameError::OutOfMemory));
        assert_eq!(a.stats().reserved_frames, 3);
        assert_eq!(a.stats().unusable_frames, 4);
        assert_eq!(a.release(x), Ok(()));
    }

    #[test]
    fn allocation_tokens_cannot_be_released_by_another_allocator() {
        let mut a = FrameAllocator::<2, 2>::new();
        let mut b = FrameAllocator::<2, 2>::new();
        a.add_range(r(0x1000, 2)).unwrap();
        b.add_range(r(0x1000, 2)).unwrap();
        let token_a = a.allocate(1).unwrap();
        let token_b = b.allocate(1).unwrap();
        assert_eq!(token_a.generation(), token_b.generation());
        assert_eq!(b.release(token_a), Err(FrameError::UnknownAllocation));
        assert_eq!(b.allocated_pages(), 1);
        a.release(token_a).unwrap();
        b.release(token_b).unwrap();
        a.audit().unwrap();
        b.audit().unwrap();
    }

    #[test]
    fn empty_range_and_one_frame_range_boundaries() {
        assert_eq!(FrameRange::new(0x1000, 0), Err(FrameError::InvalidRange));
        let mut a = FrameAllocator::<1, 1>::new();
        a.add_range(r(0x1000, 1)).unwrap();
        let x = a.allocate(1).unwrap();
        assert_eq!(x.end(), Ok(0x2000));
        assert_eq!(a.allocate(1), Err(FrameError::OutOfMemory));
        a.release(x).unwrap();
        a.audit().unwrap();
    }

    #[test]
    fn metadata_capacity_failure_is_transactional() {
        let mut a = FrameAllocator::<1, 2>::new();
        a.add_range(r(0x1000, 1)).unwrap();
        a.add_range(r(0x3000, 1)).unwrap_err();
        assert_eq!(a.free_ranges().collect::<Vec<_>>(), vec![r(0x1000, 1)]);
        assert_eq!(a.managed_pages(), 1);
        assert_eq!(a.stats().metadata_capacity_failures, 1);
        let token = a.allocate(1).unwrap();
        assert_eq!(a.allocate(1), Err(FrameError::OutOfMemory));
        a.release(token).unwrap();
        a.audit().unwrap();
    }

    #[test]
    fn aligned_split_metadata_exhaustion_does_not_consume_frames() {
        let mut a = FrameAllocator::<1, 2>::new();
        a.add_range(r(0x1000, 16)).unwrap();
        let before = snapshot(&a);
        assert_eq!(a.allocate_aligned(1, 0x8000), Err(FrameError::Capacity));
        assert_eq!(snapshot(&a), before);
        assert_eq!(a.stats().metadata_capacity_failures, 1);
        a.audit().unwrap();
    }

    #[test]
    fn release_metadata_failure_keeps_ownership_record_live() {
        let mut a = FrameAllocator::<1, 2>::new();
        a.add_range(r(0x1000, 5)).unwrap();
        let first = a.allocate(1).unwrap();
        let _second = a.allocate(1).unwrap();
        // The free tail occupies the only free-range slot. The first allocation
        // is separated from it by the still-live second allocation.
        let before = snapshot(&a);
        assert_eq!(a.release(first), Err(FrameError::Capacity));
        assert_eq!(snapshot(&a), before);
        assert_eq!(a.allocation_count(), 2);
        assert_eq!(a.stats().metadata_capacity_failures, 1);
        a.audit().unwrap();
    }

    #[test]
    fn generation_exhaustion_never_wraps() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(r(0x1000, 2)).unwrap();
        a.set_next_generation_for_test(u32::MAX);
        let last = a.allocate(1).unwrap();
        assert_eq!(last.generation(), u32::MAX);
        assert_eq!(a.allocate(1), Err(FrameError::GenerationExhausted));
        a.release(last).unwrap();
        assert_eq!(a.allocate(1), Err(FrameError::GenerationExhausted));
        a.audit().unwrap();
    }

    #[test]
    fn failed_insert_and_failed_release_preserve_allocator_accounting() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(r(0x1000, 2)).unwrap();
        let before = snapshot(&a);
        assert_eq!(a.add_range(r(0x2000, 2)), Err(FrameError::InvalidRange));
        assert_eq!(snapshot(&a), before);
        assert_eq!(
            a.release(FrameToken {
                start: 0x1000,
                pages: 1,
                generation: 1,
                owner_id: u64::MAX,
            }),
            Err(FrameError::UnknownAllocation)
        );
        assert_eq!(snapshot(&a), before);
    }

    #[test]
    fn inventory_is_one_shot_and_accounting_is_consistent() {
        let mut a = FrameAllocator::<2, 2>::new();
        a.add_range(r(0x1000, 3)).unwrap();
        a.set_handoff_inventory(4, 5, 1).unwrap();
        assert_eq!(
            a.set_handoff_inventory(0, 0, 0),
            Err(FrameError::InventoryAlreadySet)
        );
        let token = a.allocate(2).unwrap();
        let stats = a.stats();
        assert_eq!(stats.eligible_frames, 4);
        assert_eq!(stats.allocated_frames, 3);
        assert_eq!(stats.available_frames, 1);
        assert_eq!(stats.reserved_frames, 4);
        assert_eq!(stats.unusable_frames, 5);
        assert_eq!(stats.metadata_limited_frames, 0);
        a.release(token).unwrap();
        a.audit().unwrap();
    }

    #[test]
    fn repeated_cycles_preserve_invariants_and_event_counts() {
        let mut a = FrameAllocator::<4, 4>::new();
        a.add_range(r(0x1000, 16)).unwrap();
        for i in 0..128u64 {
            let token = a.allocate((i % 4) + 1).unwrap();
            a.audit().unwrap();
            a.release(token).unwrap();
            a.audit().unwrap();
        }
        let stats = a.stats();
        assert_eq!(stats.available_frames, 16);
        assert_eq!(stats.successful_allocations, 128);
        assert_eq!(stats.successful_releases, 128);
        assert_eq!(stats.failed_allocations, 0);
    }
}
