use crate::{frame_alloc::{FrameAllocator, FrameRange}, h2::{constraints::AllocationConstraints,
    owner::FrameOwner, ownership::H2Memory}};
use super::*;
use super::{candidate::Candidate, policy::{ConservativePolicy, ReclaimPolicy}};

fn setup() -> FrameAllocator<8, 8> {
    let mut allocator = FrameAllocator::new();
    allocator.add_range(FrameRange::new(0x10_0000, 64).unwrap()).unwrap();
    allocator
}
fn owned<'a>(allocator: &'a mut FrameAllocator<8, 8>) -> H2Memory<'a, 8, 8, 16> {
    H2Memory::new(allocator)
}
fn allocate(memory: &mut H2Memory<'_, 8, 8, 16>) -> crate::h2::handle::H2FrameHandle {
    memory.allocate(FrameOwner::Cache, AllocationConstraints::new(2)).unwrap()
}

#[test]
fn successful_reclamation_returns_frames_through_h2() {
    let mut allocator = setup();
    let before = allocator.free_pages();
    {
        let mut memory = owned(&mut allocator);
        let handle = allocate(&mut memory);
        let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
        let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
        let result = h3.reclaim(id).unwrap();
        assert_eq!(result.pages, 2);
        assert_eq!(h3.registry().get(id).unwrap().state(), LifecycleState::Reclaimed);
        assert!(h3.audit().is_ok());
    }
    assert_eq!(allocator.free_pages(), before);
}
#[test]
fn pinned_allocations_are_not_reclaimed() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    let pin = h3.pin(id).unwrap();
    assert_eq!(h3.reclaim(id), Err(H3Error::Pinned));
    h3.unpin(pin).unwrap();
    assert!(h3.reclaim(id).is_ok());
}
#[test]
fn outstanding_references_block_reclamation() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.retain(id).unwrap();
    assert_eq!(h3.reclaim(id), Err(H3Error::Referenced));
    h3.release_reference(id).unwrap();
    assert!(h3.reclaim(id).is_ok());
}
#[test]
fn stale_generation_is_rejected_after_record_removal() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.reclaim(id).unwrap();
    h3.registry.remove_reclaimed(id).unwrap();
    assert_eq!(h3.registry.get(id).err(), Some(H3Error::StaleGeneration));
}
#[test]
fn reservations_exclude_overlapping_ranges() {
    let mut book = reservation::ReservationBook::<2>::new();
    book.reserve(reservation::PhysicalReservation { start: 0x20_0000, pages: 2 }).unwrap();
    assert!(book.overlaps(0x20_1000, 1).unwrap());
    assert_eq!(book.reserve(reservation::PhysicalReservation { start: 0x20_1000, pages: 1 }), Err(H3Error::Reserved));
}
#[test]
fn invalid_state_transitions_are_rejected() {
    let mut state = LifecycleState::Reclaimed;
    assert_eq!(state.transition(LifecycleState::Eligible), Err(H3Error::InvalidTransition));
}
#[test]
fn queue_detects_exhaustion_and_empty_state() {
    let mut q = reclaim_queue::ReclaimQueue::<1>::new();
    assert!(q.is_empty());
    let c = Candidate { id: record::AllocationId { slot: 0, generation: 1 },
        pages: 1, priority: Priority::Low, cost: 1, reclaimable: true };
    q.push(c).unwrap();
    assert_eq!(q.push(c), Err(H3Error::QueueFull));
    assert_eq!(q.pop(), Some(c));
    assert_eq!(q.pop(), None);
}
#[test]
fn h2_audit_remains_valid_after_reclamation() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.reclaim(id).unwrap();
    assert!(h3.audit().is_ok());
}


#[test]
fn repeated_request_is_idempotent() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.request(id).unwrap();
    h3.request(id).unwrap();
    assert_eq!(h3.queued(), 1);
}
#[test]
fn protected_allocations_are_not_reclaimed() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, false).unwrap();
    assert_eq!(h3.reclaim(id), Err(H3Error::NotReclaimable));
}


#[test]
fn partial_batch_failure_reports_committed_releases_without_fake_rollback() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let first = allocate(&mut memory);
    let second = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let a = h3.register(first, FrameOwner::Cache, Priority::Low, true).unwrap();
    let b = h3.register(second, FrameOwner::Cache, Priority::Low, true).unwrap();
    let pin = h3.pin(b).unwrap();
    let result = h3.reclaim_batch(&[a, b]);
    assert_eq!(result.attempted, 2);
    assert_eq!(result.reclaimed, 1);
    assert_eq!(result.pages_relinquished, 2);
    assert_eq!(result.failed, Some((b, H3Error::Pinned)));
    assert_eq!(h3.registry().get(a).unwrap().state(), LifecycleState::Reclaimed);
    assert_eq!(h3.registry().get(b).unwrap().state(), LifecycleState::Registered);
    h3.unpin(pin).unwrap();
    assert!(h3.reclaim(b).is_ok());
}


#[test]
fn conservative_policy_rejects_critical_allocations_even_on_direct_reclaim() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Critical, true).unwrap();

    assert_eq!(h3.reclaim(id), Err(H3Error::NotReclaimable));
    assert_eq!(h3.request(id), Err(H3Error::NotReclaimable));
    assert!(h3.plan(&h3.policy()).unwrap().iter().next().is_none());
    assert!(h3.audit().is_ok());
}

#[test]
fn conservative_policy_orders_lower_importance_before_higher_importance() {
    let policy = ConservativePolicy;
    let background = Candidate {
        id: record::AllocationId { slot: 0, generation: 1 },
        pages: 1, priority: Priority::Background, cost: 0, reclaimable: true,
    };
    let high = Candidate {
        id: record::AllocationId { slot: 1, generation: 1 },
        pages: 1, priority: Priority::High, cost: 0, reclaimable: true,
    };
    assert!(policy.score(&background) > policy.score(&high));
    assert!(policy.permits(&background));
    assert!(policy.permits(&high));
    assert!(!policy.permits(&Candidate { priority: Priority::Critical, ..high }));
}

#[test]
fn reclaim_relinquishes_only_h3_lease_when_h2_has_another_lease() {
    let mut allocator = setup();
    let before = allocator.free_pages();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut shared = memory.retain(&handle).unwrap();

    {
        let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
        let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
        let outcome = h3.reclaim(id).unwrap();
        assert_eq!(outcome.pages, 2);
        assert_eq!(h3.registry().get(id).unwrap().state(), LifecycleState::Reclaimed);
        assert_eq!(h3.statistics().live_records, 0);
        assert!(h3.audit().is_ok());
    }

    // The other H2 lease remains authoritative; H3 must not claim those frames
    // were physically returned to H1 while a valid lease still exists.
    assert!(memory.validate(&shared));
    assert_eq!(memory.stats().ownership.live_allocations, 1);
    assert_eq!(memory.stats().frames.available_frames, before - 2);
    memory.release(&mut shared).unwrap();
    assert_eq!(memory.stats().frames.available_frames, before);
    memory.shutdown().unwrap();
}


#[test]
fn default_queue_capacity_is_bounded_by_registry_capacity() {
    let mut allocator = FrameAllocator::<8, 8>::new();
    allocator.add_range(FrameRange::new(0x10_0000, 64).unwrap()).unwrap();
    let mut memory = H2Memory::<8, 8, 8>::new(&mut allocator);
    assert!(Reclaimer::new(&mut memory, H3Config::default()).is_ok());
}

#[test]
fn direct_reclaim_removes_its_pending_queue_entry() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.request(id).unwrap();
    assert_eq!(h3.queued(), 1);
    h3.reclaim(id).unwrap();
    assert_eq!(h3.queued(), 0);
    assert_eq!(h3.reclaim_next(), Ok(None));
}

#[test]
fn protecting_or_deferring_a_queued_record_removes_stale_work() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let a = allocate(&mut memory);
    let b = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let protected = h3.register(a, FrameOwner::Cache, Priority::Low, true).unwrap();
    let deferred = h3.register(b, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.request(protected).unwrap();
    h3.request(deferred).unwrap();
    assert_eq!(h3.queued(), 2);
    h3.protect(protected).unwrap();
    h3.defer(deferred).unwrap();
    assert_eq!(h3.queued(), 0);
}

#[test]
fn quarantine_is_available_from_registered_and_eligible_states() {
    let mut allocator = setup();
    let mut memory = owned(&mut allocator);
    let handle = allocate(&mut memory);
    let mut h3 = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = h3.register(handle, FrameOwner::Cache, Priority::Low, true).unwrap();
    h3.quarantine(id).unwrap();
    assert_eq!(h3.reclaim(id), Err(H3Error::Quarantined));
}
