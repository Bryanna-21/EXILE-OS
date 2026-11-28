//! Atomic ownership transfer from the early allocator into the physical frame allocator.
//! The receiver accepts every validated free range or none; only successful acceptance
//! seals the early allocator. The production FrameAllocator stages changes in a private
//! copy and publishes them only after every range and invariant has been validated.
#![allow(dead_code)]
use crate::early_alloc::{EarlyAllocator, State};
use crate::range::{self, PAGE_SIZE, PhysRange};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkError(pub u32);

pub trait FrameSink {
    /// Accepts every range or none. An error must leave receiver state unchanged.
    fn accept_all(&mut self, ranges: &[PhysRange]) -> Result<(), SinkError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoffError {
    NotActive(State),
    Audit(&'static str),
    InvalidRange { index: usize, why: &'static str },
    Sink(SinkError),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoffReport {
    pub ranges: usize,
    pub bytes: u64,
    pub allocated_bytes: u64,
    pub withdrawn_bytes: u64,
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

pub fn handoff<const F: usize, const R: usize, const A: usize, S: FrameSink>(
    alloc: &mut EarlyAllocator<F, R, A>,
    sink: &mut S,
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
    };
    if report.ranges > 0 {
        sink.accept_all(alloc.free_ranges())
            .map_err(HandoffError::Sink)?;
    }
    alloc.seal_after_transfer();
    Ok(report)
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

/// Production receiver: validate and stage every incoming range in a private copy,
/// then publish the new allocator state once all ranges have been accepted.
impl<const R: usize, const A: usize> FrameSink for crate::frame_alloc::FrameAllocator<R, A> {
    fn accept_all(&mut self, ranges: &[PhysRange]) -> Result<(), SinkError> {
        use crate::frame_alloc::{FrameAllocator, FrameError, FrameRange};
        let mut staged: FrameAllocator<R, A> = self.clone();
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
        staged.audit().map_err(|_| SinkError(6))?;
        *self = staged;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};
    use crate::reserve::{ReservationSet, ReserveKind};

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
                .all(|g| !g.overlaps(&allocated) && !g.overlaps(&r(0x8000, 0x9000)))
        );
        assert_eq!(
            sink.ranges().iter().map(|g| g.len()).sum::<u64>(),
            report.bytes
        );
        assert_eq!(a.state(), State::Sealed);
        a.check_invariants().unwrap();
    }

    #[test]
    fn refusing_receiver_leaves_early_allocator_unchanged() {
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
        a.check_invariants().unwrap();
    }

    #[test]
    fn undersized_recording_sink_rejects_without_partial_acceptance() {
        let mut a = active();
        let mut sink = RecordingSink::<1>::new();
        assert_eq!(
            handoff(&mut a, &mut sink),
            Err(HandoffError::Sink(SinkError(1)))
        );
        assert!(sink.ranges().is_empty());
        assert_eq!(a.state(), State::Active);
    }

    #[test]
    fn production_receiver_accepts_complete_handoff_and_feeds_e3_frames() {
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
    fn production_receiver_refusal_is_atomic_for_capacity_and_overlap() {
        let mut receiver = FrameAllocator::<1, 4>::new();
        receiver
            .add_range(FrameRange::new(0x1000, 1).unwrap())
            .unwrap();
        let before = receiver.free_ranges().collect::<std::vec::Vec<_>>();
        let incoming = [r(0x3000, 0x4000), r(0x5000, 0x6000)];
        assert!(receiver.accept_all(&incoming).is_err());
        assert_eq!(receiver.free_ranges().collect::<std::vec::Vec<_>>(), before);
        receiver.audit().unwrap();

        let overlap = [r(0x1000, 0x2000)];
        assert!(receiver.accept_all(&overlap).is_err());
        assert_eq!(receiver.free_ranges().collect::<std::vec::Vec<_>>(), before);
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

    #[test]
    fn corrupt_early_state_is_not_transferred() {
        let mut early = active();
        early.alloc(0x1000, 1).unwrap();
        let mut corrupted = early.clone();
        corrupted.corrupt_free_for_test(0, r(0x1000, 0x2000));
        let mut sink = RecordingSink::<8>::new();
        assert!(matches!(
            handoff(&mut corrupted, &mut sink),
            Err(HandoffError::Audit(_))
        ));
        assert!(sink.ranges().is_empty());
        assert_eq!(corrupted.state(), State::Active);
    }

    #[test]
    fn empty_free_list_seals_without_calling_receiver() {
        let mut early = EarlyAllocator::<2, 2, 2>::new();
        early
            .init([r(0x1000, 0x3000)], ReservationSet::new(), u64::MAX)
            .unwrap();
        early.alloc(0x2000, 1).unwrap();
        let mut sink = RecordingSink::<1>::new();
        let report = handoff(&mut early, &mut sink).unwrap();
        assert_eq!((report.ranges, report.bytes), (0, 0));
        assert_eq!(early.state(), State::Sealed);
    }

    #[test]
    fn late_reserved_pages_are_never_transferred() {
        let mut early = active();
        early
            .reserve_late(r(0x10_010, 0x10_020), ReserveKind::AllocatorMeta)
            .unwrap();
        let mut sink = RecordingSink::<8>::new();
        handoff(&mut early, &mut sink).unwrap();
        assert!(
            sink.ranges()
                .iter()
                .all(|g| !g.overlaps(&r(0x10_000, 0x11_000)))
        );
    }
}
