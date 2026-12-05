//! Additional deterministic H2 contract tests, included by the H2 test module.
use super::*;
use crate::frame_alloc::{FrameAllocator, FrameError, FrameRange};
#[test]
fn alignment_is_preserved_for_multi_page_runs() {
    let mut a = FrameAllocator::<4, 8>::new();
    a.add_range(FrameRange::new(0x20_0000, 32).unwrap()).unwrap();
    let mut m = H2Memory::<4, 8, 8>::new(&mut a);
    let mut h = m.allocate(FrameOwner::Kernel, AllocationConstraints { pages: 3, alignment: 0x20_000, max_address: u64::MAX }).unwrap();
    assert_eq!(h.physical() % 0x20_000, 0);
    assert_eq!(h.pages(), 3);
    m.release(&mut h).unwrap(); m.shutdown().unwrap();
}
#[test]
fn invalid_alignment_is_rejected_before_touching_allocator() {
    let mut a = FrameAllocator::<4, 8>::new();
    a.add_range(FrameRange::new(0x20_0000, 32).unwrap()).unwrap();
    let before = a.free_pages();
    let mut m = H2Memory::<4, 8, 8>::new(&mut a);
    assert_eq!(m.allocate(FrameOwner::Kernel, AllocationConstraints { pages: 1, alignment: 3000, max_address: u64::MAX }), Err(H2Error::InvalidConstraints));
    assert_eq!(m.stats().frames.available_frames, before);
    m.shutdown().unwrap();
}
#[test]
fn releasing_a_lease_with_a_pin_defers_until_final_unpin() {
    let mut a = FrameAllocator::<4, 8>::new();
    a.add_range(FrameRange::new(0x20_0000, 32).unwrap()).unwrap();
    let before = a.free_pages();
    let mut m = H2Memory::<4, 8, 8>::new(&mut a);
    let mut h = m.allocate(FrameOwner::Kernel, AllocationConstraints::new(1)).unwrap();
    let mut p1 = m.pin(&h).unwrap();
    let mut p2 = m.pin(&h).unwrap();
    m.release(&mut h).unwrap();
    m.unpin(&mut p1).unwrap();
    assert_eq!(m.stats().frames.available_frames, before - 1);
    m.unpin(&mut p2).unwrap();
    assert_eq!(m.stats().frames.available_frames, before);
    m.shutdown().unwrap();
}

// H2 regression: a busy shutdown must not consume the owner.
#[test]
fn busy_shutdown_preserves_owner_for_retry() {
    let mut a = FrameAllocator::<4, 8>::new();
    a.add_range(FrameRange::new(0x20_0000, 32).unwrap()).unwrap();

    let mut m = H2Memory::<4, 8, 8>::new(&mut a);
    let mut h = m.allocate(
        FrameOwner::Kernel,
        AllocationConstraints::new(1),
    ).unwrap();

    assert_eq!(m.shutdown(), Err(H2Error::Busy));

    m.release(&mut h).unwrap();
    assert_eq!(m.shutdown(), Ok(()));
}

// H2 regression: a pin guard must not cross H2Memory instance boundaries.
#[test]
fn pin_guard_from_another_instance_is_rejected() {
    let mut first_allocator = FrameAllocator::<4, 8>::new();
    first_allocator.add_range(
        FrameRange::new(0x20_0000, 32).unwrap()
    ).unwrap();

    let mut stale_pin;
    {
        let mut first = H2Memory::<4, 8, 8>::new(&mut first_allocator);
        let handle = first.allocate(
            FrameOwner::Kernel,
            AllocationConstraints::new(1),
        ).unwrap();

        stale_pin = first.pin(&handle).unwrap();
    }

    let mut second_allocator = FrameAllocator::<4, 8>::new();
    second_allocator.add_range(
        FrameRange::new(0x40_0000, 32).unwrap()
    ).unwrap();

    let mut second = H2Memory::<4, 8, 8>::new(&mut second_allocator);
    let mut second_handle = second.allocate(
        FrameOwner::Kernel,
        AllocationConstraints::new(1),
    ).unwrap();

    assert_eq!(
        second.unpin(&mut stale_pin),
        Err(H2Error::StaleHandle),
    );

    second.release(&mut second_handle).unwrap();
    assert_eq!(second.shutdown(), Ok(()));
}

// H2 regression: successful shutdown permanently closes the ownership manager.
#[test]
fn successful_shutdown_closes_manager() {
    let mut a = FrameAllocator::<4, 8>::new();
    a.add_range(FrameRange::new(0x20_0000, 32).unwrap()).unwrap();
    let mut m = H2Memory::<4, 8, 4>::new(&mut a);

    let mut h = m.allocate(
        FrameOwner::Kernel,
        AllocationConstraints::new(1),
    ).unwrap();

    m.release(&mut h).unwrap();
    assert_eq!(m.shutdown(), Ok(()));
    assert_eq!(m.shutdown(), Ok(()));
    assert_eq!(
        m.allocate(FrameOwner::Kernel, AllocationConstraints::new(1)),
        Err(H2Error::Closed),
    );
    assert!(!m.validate(&h));
    assert!(m.audit().is_ok());
}
// H2 regression: failed allocator release preserves the lease for retry.
#[test]
fn failed_release_keeps_handle_and_can_be_retried() {
    let mut a = FrameAllocator::<1, 2>::new();
    a.add_range(FrameRange::new(0x20_0000, 5).unwrap()).unwrap();
    let before = a.free_pages();

    let mut m = H2Memory::<1, 2, 2>::new(&mut a);

    let mut first = m.allocate(
        FrameOwner::Kernel,
        AllocationConstraints::new(1),
    ).unwrap();

    let mut second = m.allocate(
        FrameOwner::Kernel,
        AllocationConstraints::new(1),
    ).unwrap();

    assert_eq!(
        m.release(&mut first),
        Err(H2Error::Allocator(FrameError::Capacity)),
    );

    assert!(first.is_active());
    assert!(m.validate(&first));
    assert_eq!(m.stats().ownership.live_leases, 2);
    m.audit().unwrap();
    assert_eq!(m.shutdown(), Err(H2Error::Busy));

    m.release(&mut second).unwrap();
    m.release(&mut first).unwrap();

    m.audit().unwrap();
    m.shutdown().unwrap();
    drop(m);

    assert_eq!(a.free_pages(), before);
}
