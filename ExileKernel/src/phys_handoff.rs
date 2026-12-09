//! Atomic ownership transfer from the early allocator into the physical frame allocator.
//! SPDX-License-Identifier: Apache-2.0
//!
//! The handoff is all-or-nothing. The early allocator is sealed only after the
//! receiver has accepted every remaining free range and its inventory metadata.
//! Reserved and non-usable firmware intervals are accounting-only: they are never
//! passed to the frame allocator as allocatable ranges.
#![allow(dead_code)]

use crate::early_alloc::{EarlyAllocator, State};
use crate::range::{self, PAGE_SIZE, PhysRange};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkError(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HandoffInventory {
    pub reserved_frames: u64,
    pub unusable_frames: u64,
    pub pre_handoff_allocated_frames: u64,
}

pub trait FrameSink {
    /// Accepts every range or none. An error must leave receiver ownership state unchanged.
    fn accept_all(&mut self, ranges: &[PhysRange]) -> Result<(), SinkError>;

    /// Accepts the same complete range set plus validated accounting categories.
    /// Legacy sinks may ignore the inventory, but the production allocator records it.
    fn accept_all_with_inventory(
        &mut self,
        ranges: &[PhysRange],
        inventory: HandoffInventory,
    ) -> Result<(), SinkError> {
        let _ = inventory;
        self.accept_all(ranges)
    }

    /// Records inventory when no free ranges remain. Legacy sinks need not store it.
    fn accept_empty_inventory(&mut self, inventory: HandoffInventory) -> Result<(), SinkError> {
        let _ = inventory;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoffError {
    NotActive(State),
    Audit(&'static str),
    InvalidRange { index: usize, why: &'static str },
    InvalidMap(&'static str),
    InventoryOverflow,
    MetadataCapacity { rejected_frames: u64 },
    Sink(SinkError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoffReport {
    pub ranges: usize,
    pub bytes: u64,
    pub allocated_bytes: u64,
    pub withdrawn_bytes: u64,
    pub reserved_frames: u64,
    pub unusable_frames: u64,
    pub pre_handoff_allocated_frames: u64,
}

fn validate_free_range<const R: usize, const A: usize>(
    r: &PhysRange,
    boot: &crate::reserve::ReservationSet<R>,
    allocs: &crate::reserve::ReservationSet<A>,
) -> Result<(), &'static str> {
    if r.start() >= r.end() {
        return Err("empty or inverted");
    }
    if !range::is_aligned(r.start(), PAGE_SIZE) || !range::is_aligned(r.end(), PAGE_SIZE) {
        return Err("not page aligned");
    }
    if r.start() < PAGE_SIZE {
        return Err("includes physical page 0");
    }
    if boot.overlaps(r) {
        return Err("overlaps a reservation");
    }
    if allocs.overlaps(r) {
        return Err("overlaps a live allocation");
    }
    Ok(())
}

fn full_frames(start: u64, end: u64, ceiling: u64) -> Result<u64, HandoffError> {
    let start = start.max(PAGE_SIZE);
    let end = end.min(ceiling);
    if start >= end {
        return Ok(0);
    }
    let Some(rounded_start) = start
        .checked_add(PAGE_SIZE - 1)
        .map(|v| v & !(PAGE_SIZE - 1))
    else {
        return Ok(0);
    };
    let rounded_end = end & !(PAGE_SIZE - 1);
    if rounded_start >= rounded_end {
        return Ok(0);
    }
    Ok((rounded_end - rounded_start) / PAGE_SIZE)
}

/// Derives whole-frame accounting from the already normalized, disjoint map.
/// Adjacent usable intervals are unioned before rounding, matching EarlyAllocator's
/// union semantics. Partial frames at category boundaries are not double-counted.
fn covered_by_usable_map(intervals: &[crate::memmap_norm::Interval], start: u64, end: u64) -> bool {
    if start >= end {
        return false;
    }
    let mut cursor = start;
    for interval in intervals {
        if interval.kind != crate::memmap_norm::Kind::Usable || interval.end <= cursor {
            continue;
        }
        if interval.start > cursor {
            return false;
        }
        cursor = interval.end.min(end);
        if cursor == end {
            return true;
        }
    }
    false
}

fn add_run_pages(
    total: &mut u64,
    run: Option<(u64, u64)>,
    ceiling: u64,
) -> Result<(), HandoffError> {
    if let Some((start, end)) = run {
        *total = total
            .checked_add(full_frames(start, end, ceiling)?)
            .ok_or(HandoffError::InventoryOverflow)?;
    }
    Ok(())
}

fn inventory_from_map<const F: usize, const R: usize, const A: usize>(
    alloc: &EarlyAllocator<F, R, A>,
    intervals: &[crate::memmap_norm::Interval],
    ceiling: u64,
) -> Result<HandoffInventory, HandoffError> {
    crate::memmap_norm::check_normalized(intervals).map_err(HandoffError::InvalidMap)?;
    for range in alloc.free_ranges() {
        if !covered_by_usable_map(intervals, range.start(), range.end()) {
            return Err(HandoffError::InvalidMap(
                "early free range is outside normalized usable memory",
            ));
        }
    }
    for reservation in alloc.allocations().as_slice() {
        let range = reservation.range();
        if !covered_by_usable_map(intervals, range.start(), range.end()) {
            return Err(HandoffError::InvalidMap(
                "early allocation is outside normalized usable memory",
            ));
        }
    }
    if alloc.managed_bytes() % PAGE_SIZE != 0
        || alloc.allocated_bytes() % PAGE_SIZE != 0
        || alloc.withdrawn_bytes() % PAGE_SIZE != 0
    {
        return Err(HandoffError::InvalidMap(
            "early allocator byte accounting is not page aligned",
        ));
    }

    let mut usable_pages = 0u64;
    let mut reserved_map_pages = 0u64;
    let mut unusable_pages = 0u64;
    let mut usable_run: Option<(u64, u64)> = None;
    let mut reserved_run: Option<(u64, u64)> = None;
    let mut unusable_run: Option<(u64, u64)> = None;

    for interval in intervals {
        if interval.start >= interval.end {
            return Err(HandoffError::InvalidMap("empty or inverted interval"));
        }
        match interval.kind {
            crate::memmap_norm::Kind::Usable => {
                add_run_pages(&mut reserved_map_pages, reserved_run.take(), ceiling)?;
                add_run_pages(&mut unusable_pages, unusable_run.take(), ceiling)?;
                match usable_run {
                    Some((start, end)) if end == interval.start => {
                        usable_run = Some((start, interval.end));
                    }
                    Some(previous) => {
                        add_run_pages(&mut usable_pages, Some(previous), ceiling)?;
                        usable_run = Some((interval.start, interval.end));
                    }
                    None => usable_run = Some((interval.start, interval.end)),
                }
            }
            crate::memmap_norm::Kind::Reserved => {
                add_run_pages(&mut usable_pages, usable_run.take(), ceiling)?;
                add_run_pages(&mut unusable_pages, unusable_run.take(), ceiling)?;
                match reserved_run {
                    Some((start, end)) if end == interval.start => {
                        reserved_run = Some((start, interval.end));
                    }
                    Some(previous) => {
                        add_run_pages(&mut reserved_map_pages, Some(previous), ceiling)?;
                        reserved_run = Some((interval.start, interval.end));
                    }
                    None => reserved_run = Some((interval.start, interval.end)),
                }
            }
            crate::memmap_norm::Kind::Unusable
            | crate::memmap_norm::Kind::AcpiReclaim
            | crate::memmap_norm::Kind::Bad => {
                add_run_pages(&mut usable_pages, usable_run.take(), ceiling)?;
                add_run_pages(&mut reserved_map_pages, reserved_run.take(), ceiling)?;
                match unusable_run {
                    Some((start, end)) if end == interval.start => {
                        unusable_run = Some((start, interval.end));
                    }
                    Some(previous) => {
                        add_run_pages(&mut unusable_pages, Some(previous), ceiling)?;
                        unusable_run = Some((interval.start, interval.end));
                    }
                    None => unusable_run = Some((interval.start, interval.end)),
                }
            }
        }
    }
    add_run_pages(&mut usable_pages, usable_run, ceiling)?;
    add_run_pages(&mut reserved_map_pages, reserved_run, ceiling)?;
    add_run_pages(&mut unusable_pages, unusable_run, ceiling)?;

    let initially_managed = alloc.managed_bytes() / PAGE_SIZE;
    if usable_pages < initially_managed {
        return Err(HandoffError::InvalidMap(
            "normalized usable map is smaller than early allocator ownership",
        ));
    }
    // Pages removed by initial reservations are the difference. Late reservations
    // were withdrawn from the early allocator after init and must also be counted.
    let initially_reserved = usable_pages - initially_managed;
    let late_reserved = alloc.withdrawn_bytes() / PAGE_SIZE;
    let reserved_frames = initially_reserved
        .checked_add(late_reserved)
        .and_then(|v| v.checked_add(reserved_map_pages))
        .ok_or(HandoffError::InventoryOverflow)?;

    Ok(HandoffInventory {
        reserved_frames,
        unusable_frames: unusable_pages,
        pre_handoff_allocated_frames: alloc.allocated_bytes() / PAGE_SIZE,
    })
}

fn handoff_inner<const F: usize, const R: usize, const A: usize, S: FrameSink>(
    alloc: &mut EarlyAllocator<F, R, A>,
    sink: &mut S,
    inventory: HandoffInventory,
) -> Result<HandoffReport, HandoffError> {
    if alloc.state() != State::Active {
        return Err(HandoffError::NotActive(alloc.state()));
    }
    alloc.check_invariants().map_err(HandoffError::Audit)?;
    let mut prev_end = 0u64;
    let mut bytes = 0u64;
    for (index, r) in alloc.free_ranges().iter().enumerate() {
        validate_free_range(r, alloc.reservations(), alloc.allocations())
            .map_err(|why| HandoffError::InvalidRange { index, why })?;
        if index > 0 && r.start() <= prev_end {
            return Err(HandoffError::InvalidRange {
                index,
                why: "unsorted or touching",
            });
        }
        prev_end = r.end();
        bytes = bytes
            .checked_add(r.len())
            .ok_or(HandoffError::InvalidRange {
                index,
                why: "byte count overflow",
            })?;
    }
    let report = HandoffReport {
        ranges: alloc.free_ranges().len(),
        bytes,
        allocated_bytes: alloc.allocated_bytes(),
        withdrawn_bytes: alloc.withdrawn_bytes(),
        reserved_frames: inventory.reserved_frames,
        unusable_frames: inventory.unusable_frames,
        pre_handoff_allocated_frames: inventory.pre_handoff_allocated_frames,
    };
    let accepted = if report.ranges == 0 {
        sink.accept_empty_inventory(inventory)
    } else {
        sink.accept_all_with_inventory(alloc.free_ranges(), inventory)
    };
    if let Err(error) = accepted {
        // SinkError(3) is the production FrameAllocator's free-range metadata
        // capacity result. The whole transfer is rejected; no prefix is published.
        if error.0 == 3 {
            return Err(HandoffError::MetadataCapacity {
                rejected_frames: bytes / PAGE_SIZE,
            });
        }
        return Err(HandoffError::Sink(error));
    }
    alloc.seal_after_transfer();
    Ok(report)
}

/// Legacy one-shot handoff for callers without a normalized map. The production
/// boot path uses `handoff_with_map` so reserved/unusable accounting is retained.
pub fn handoff<const F: usize, const R: usize, const A: usize, S: FrameSink>(
    alloc: &mut EarlyAllocator<F, R, A>,
    sink: &mut S,
) -> Result<HandoffReport, HandoffError> {
    let inventory = HandoffInventory {
        pre_handoff_allocated_frames: alloc.allocated_bytes() / PAGE_SIZE,
        ..HandoffInventory::default()
    };
    handoff_inner(alloc, sink, inventory)
}

/// Production handoff using the same normalized map that seeded EarlyAllocator.
/// `ceiling` must be the same physical-address ceiling used during early init.
pub fn handoff_with_map<const F: usize, const R: usize, const A: usize, S: FrameSink>(
    alloc: &mut EarlyAllocator<F, R, A>,
    sink: &mut S,
    intervals: &[crate::memmap_norm::Interval],
    ceiling: u64,
) -> Result<HandoffReport, HandoffError> {
    let inventory = inventory_from_map(alloc, intervals, ceiling)?;
    handoff_inner(alloc, sink, inventory)
}

#[derive(Debug, Clone)]
pub struct RecordingSink<const N: usize> {
    ranges: [PhysRange; N],
    len: usize,
}

impl<const N: usize> RecordingSink<N> {
    pub const fn new() -> Self {
        Self {
            ranges: [PhysRange::UNUSED; N],
            len: 0,
        }
    }
    pub fn ranges(&self) -> &[PhysRange] {
        &self.ranges[..self.len]
    }
}

impl<const N: usize> Default for RecordingSink<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> FrameSink for RecordingSink<N> {
    fn accept_all(&mut self, ranges: &[PhysRange]) -> Result<(), SinkError> {
        if self.len != 0 || ranges.len() > N {
            return Err(SinkError(1));
        }
        self.ranges[..ranges.len()].copy_from_slice(ranges);
        self.len = ranges.len();
        Ok(())
    }
}

/// Production receiver. Every range and inventory count is staged on a clone;
/// receiver state is published only after all validations and the audit pass.
impl<const R: usize, const A: usize> FrameSink for crate::frame_alloc::FrameAllocator<R, A> {
    fn accept_all(&mut self, ranges: &[PhysRange]) -> Result<(), SinkError> {
        self.accept_ranges(ranges, HandoffInventory::default())
    }

    fn accept_all_with_inventory(
        &mut self,
        ranges: &[PhysRange],
        inventory: HandoffInventory,
    ) -> Result<(), SinkError> {
        self.accept_ranges(ranges, inventory)
    }

    fn accept_empty_inventory(&mut self, inventory: HandoffInventory) -> Result<(), SinkError> {
        self.accept_ranges(&[], inventory)
    }
}

impl<const R: usize, const A: usize> crate::frame_alloc::FrameAllocator<R, A> {
    fn accept_ranges(
        &mut self,
        ranges: &[PhysRange],
        inventory: HandoffInventory,
    ) -> Result<(), SinkError> {
        use crate::frame_alloc::{FrameAllocator, FrameError, FrameRange};
        let mut staged: FrameAllocator<R, A> = self.staged_copy();
        for range in ranges {
            if range.start() < PAGE_SIZE
                || range.start() % PAGE_SIZE != 0
                || range.end() % PAGE_SIZE != 0
                || range.len() == 0
                || range.len() % PAGE_SIZE != 0
            {
                return Err(SinkError(2));
            }
            let pages = range.len() / PAGE_SIZE;
            let frame_range = FrameRange::new(range.start(), pages).map_err(|e| {
                SinkError(match e {
                    FrameError::Capacity => 3,
                    FrameError::Overflow => 4,
                    _ => 2,
                })
            })?;
            staged.add_range(frame_range).map_err(|e| {
                SinkError(match e {
                    FrameError::Capacity => 3,
                    FrameError::Overflow => 4,
                    _ => 5,
                })
            })?;
        }
        staged
            .set_handoff_inventory(
                inventory.reserved_frames,
                inventory.unusable_frames,
                inventory.pre_handoff_allocated_frames,
            )
            .map_err(|e| SinkError(if e == FrameError::Overflow { 4 } else { 7 }))?;
        staged.audit().map_err(|_| SinkError(6))?;
        *self = staged;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};
    use crate::memmap_norm::{Interval, Kind};
    use crate::reserve::{ReservationSet, ReserveKind};
    use std::vec::Vec;

    type Al = EarlyAllocator<8, 8, 16>;
    fn r(s: u64, e: u64) -> PhysRange {
        PhysRange::new(s, e).unwrap()
    }
    fn active() -> Al {
        let mut reservations = ReservationSet::<8>::new();
        reservations
            .add(r(0x8000, 0x9000), ReserveKind::KernelImage)
            .unwrap();
        let mut allocator = Al::new();
        allocator
            .init([r(0, 0x20_000)], reservations, u64::MAX)
            .unwrap();
        allocator
    }
    struct Refuse;
    impl FrameSink for Refuse {
        fn accept_all(&mut self, _: &[PhysRange]) -> Result<(), SinkError> {
            Err(SinkError(7))
        }
    }

    #[test]
    fn hands_over_only_unreserved_unallocated_pages() {
        let mut a = active();
        let allocated = a.alloc(0x2000, 1).unwrap();
        let mut sink = RecordingSink::<8>::new();
        let report = handoff(&mut a, &mut sink).unwrap();
        assert_eq!(report.allocated_bytes, 0x2000);
        assert!(
            sink.ranges()
                .iter()
                .all(|g| { !g.overlaps(&allocated) && !g.overlaps(&r(0x8000, 0x9000)) })
        );
        assert_eq!(
            sink.ranges().iter().map(|g| g.len()).sum::<u64>(),
            report.bytes
        );
        assert_eq!(a.state(), State::Sealed);
        a.check_invariants().unwrap();
    }

    #[test]
    fn refusing_receiver_and_capacity_failure_are_atomic() {
        let mut a = active();
        let before = (a.free_ranges().to_vec(), a.allocated_bytes(), a.state());
        assert_eq!(
            handoff(&mut a, &mut Refuse),
            Err(HandoffError::Sink(SinkError(7)))
        );
        assert_eq!(
            (a.free_ranges().to_vec(), a.allocated_bytes(), a.state()),
            before
        );
        let mut small = FrameAllocator::<1, 8>::new();
        let offered_frames =
            a.free_ranges().iter().map(|range| range.len()).sum::<u64>() / PAGE_SIZE;
        assert_eq!(
            handoff(&mut a, &mut small),
            Err(HandoffError::MetadataCapacity {
                rejected_frames: offered_frames,
            })
        );
        assert_eq!(
            (a.free_ranges().to_vec(), a.allocated_bytes(), a.state()),
            before
        );
        a.check_invariants().unwrap();
    }

    #[test]
    fn production_receiver_accepts_handoff_and_frame_source_lease() {
        let mut early = active();
        let mut frames = FrameAllocator::<8, 32>::new();
        let report = handoff(&mut early, &mut frames).unwrap();
        assert_eq!(frames.managed_pages() * PAGE_SIZE, report.bytes);
        assert_eq!(frames.free_pages(), report.bytes / PAGE_SIZE);
        frames.audit().unwrap();
        let mut source =
            crate::e3::vm::frame_source::AllocatorFrameSource::<8, 32, 8>::new(&mut frames);
        use crate::e3::vm::frame_source::FrameSource;
        let lease = source.allocate().unwrap();
        assert!(source.validate(lease));
        source.release(lease).unwrap();
        assert!(!source.validate(lease));
    }

    #[test]
    fn normalized_map_inventory_separates_usable_reserved_and_unusable() {
        let mut early = Al::new();
        let mut reservations = ReservationSet::<8>::new();
        reservations
            .add(r(0x3000, 0x4000), ReserveKind::KernelImage)
            .unwrap();
        early
            .init([r(0x1000, 0x9000)], reservations, 0x11000)
            .unwrap();
        let map = [
            Interval {
                start: 0x1000,
                end: 0x9000,
                kind: Kind::Usable,
                source: 0,
            },
            Interval {
                start: 0x9000,
                end: 0xD000,
                kind: Kind::Reserved,
                source: 1,
            },
            Interval {
                start: 0xD000,
                end: 0x11000,
                kind: Kind::Bad,
                source: 2,
            },
        ];
        let inventory = inventory_from_map(&early, &map, 0x11000).unwrap();
        assert_eq!(inventory.reserved_frames, 5); // 1 in usable + 4 firmware-reserved
        assert_eq!(inventory.unusable_frames, 4);
    }

    #[test]
    fn production_map_handoff_never_offers_reserved_or_unusable_frames() {
        let mut early = Al::new();
        let mut reservations = ReservationSet::<8>::new();
        reservations
            .add(r(0x3000, 0x4000), ReserveKind::KernelImage)
            .unwrap();
        early
            .init([r(0x1000, 0x9000)], reservations, 0x11000)
            .unwrap();
        let map = [
            Interval {
                start: 0x1000,
                end: 0x9000,
                kind: Kind::Usable,
                source: 0,
            },
            Interval {
                start: 0x9000,
                end: 0xD000,
                kind: Kind::Reserved,
                source: 1,
            },
            Interval {
                start: 0xD000,
                end: 0x11000,
                kind: Kind::Bad,
                source: 2,
            },
        ];
        let mut frames = FrameAllocator::<8, 8>::new();
        let report = handoff_with_map(&mut early, &mut frames, &map, 0x11000).unwrap();
        let free: Vec<_> = frames.free_ranges().collect();
        assert_eq!(
            free,
            vec![
                FrameRange::new(0x1000, 2).unwrap(),
                FrameRange::new(0x4000, 5).unwrap()
            ]
        );
        assert!(free.iter().all(|range| {
            let end = range.checked_end().unwrap();
            end <= 0x9000 && !(range.start < 0x4000 && 0x3000 < end)
        }));
        assert_eq!(report.reserved_frames, 5);
        assert_eq!(report.unusable_frames, 4);
        assert_eq!(frames.stats().available_frames, 7);
        assert_eq!(frames.stats().reserved_frames, 5);
        assert_eq!(frames.stats().unusable_frames, 4);
        frames.audit().unwrap();
    }

    #[test]
    fn map_handoff_rejects_a_different_usable_address_range() {
        let mut early = Al::new();
        early
            .init([r(0x1000, 0x3000)], ReservationSet::new(), 0x3000)
            .unwrap();
        let wrong_map = [Interval {
            start: 0x4000,
            end: 0x6000,
            kind: Kind::Usable,
            source: 0,
        }];
        let mut frames = FrameAllocator::<8, 8>::new();
        assert!(matches!(
            handoff_with_map(&mut early, &mut frames, &wrong_map, 0x6000),
            Err(HandoffError::InvalidMap(_))
        ));
        assert_eq!(early.state(), State::Active);
        assert_eq!(frames.managed_pages(), 0);
    }

    #[test]
    fn adjacent_reserved_and_unusable_entries_are_unioned_before_page_rounding() {
        let mut early = Al::new();
        early
            .init([r(0x1000, 0x2000)], ReservationSet::new(), 0x7000)
            .unwrap();
        let map = [
            Interval {
                start: 0x1000,
                end: 0x3000,
                kind: Kind::Usable,
                source: 0,
            },
            Interval {
                start: 0x3000,
                end: 0x3800,
                kind: Kind::Reserved,
                source: 1,
            },
            Interval {
                start: 0x3800,
                end: 0x5000,
                kind: Kind::Reserved,
                source: 2,
            },
            Interval {
                start: 0x5000,
                end: 0x5800,
                kind: Kind::Bad,
                source: 3,
            },
            Interval {
                start: 0x5800,
                end: 0x7000,
                kind: Kind::AcpiReclaim,
                source: 4,
            },
        ];
        let inventory = inventory_from_map(&early, &map, 0x7000).unwrap();
        assert_eq!(inventory.reserved_frames, 3); // 1 initially reserved usable frame + 2 firmware-reserved
        assert_eq!(inventory.unusable_frames, 2);
    }

    #[test]
    fn adjacent_usable_map_entries_are_unioned_before_page_rounding() {
        let mut early = Al::new();
        early
            .init([r(0x1000, 0x3000)], ReservationSet::new(), 0x3000)
            .unwrap();
        let map = [
            Interval {
                start: 0x1000,
                end: 0x1800,
                kind: Kind::Usable,
                source: 0,
            },
            Interval {
                start: 0x1800,
                end: 0x3000,
                kind: Kind::Usable,
                source: 1,
            },
        ];
        let inventory = inventory_from_map(&early, &map, 0x3000).unwrap();
        assert_eq!(inventory.reserved_frames, 0);
    }

    #[test]
    fn empty_free_list_seals_and_records_pre_handoff_allocation() {
        let mut early = Al::new();
        early
            .init([r(0x1000, 0x2000)], ReservationSet::new(), 0x2000)
            .unwrap();
        early.alloc_pages(1).unwrap();
        let map = [Interval {
            start: 0x1000,
            end: 0x2000,
            kind: Kind::Usable,
            source: 0,
        }];
        let mut frames = FrameAllocator::<2, 2>::new();
        let report = handoff_with_map(&mut early, &mut frames, &map, 0x2000).unwrap();
        assert_eq!(report.ranges, 0);
        assert_eq!(report.bytes, 0);
        assert_eq!(frames.stats().eligible_frames, 1);
        assert_eq!(frames.stats().allocated_frames, 1);
        assert_eq!(frames.stats().available_frames, 0);
        assert_eq!(early.state(), State::Sealed);
        frames.audit().unwrap();
    }

    #[test]
    fn handoff_is_one_shot_and_uninitialized_allocator_is_rejected() {
        let mut uninitialized = Al::new();
        let mut empty_sink = RecordingSink::<8>::new();
        assert_eq!(
            handoff(&mut uninitialized, &mut empty_sink),
            Err(HandoffError::NotActive(State::Uninit))
        );
        let mut early = active();
        let mut sink = RecordingSink::<8>::new();
        handoff(&mut early, &mut sink).unwrap();
        let mut second = RecordingSink::<8>::new();
        assert_eq!(
            handoff(&mut early, &mut second),
            Err(HandoffError::NotActive(State::Sealed))
        );
        assert!(second.ranges().is_empty());
    }
}
