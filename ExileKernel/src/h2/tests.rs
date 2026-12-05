use super::*;
use crate::frame_alloc::{FrameAllocator, FrameRange};
fn allocator() -> FrameAllocator<8, 32> {
    let mut a = FrameAllocator::new();
    a.add_range(FrameRange::new(0x20_0000, 64).unwrap()).unwrap();
    a
}
#[test]
fn allocate_retain_release_and_reuse() {
    let mut a = allocator(); let before = a.free_pages();
    let mut m = H2Memory::<8, 32, 16>::new(&mut a);
    let mut h = m.allocate(FrameOwner::Kernel, AllocationConstraints::new(2)).unwrap();
    let mut shared = m.retain(&h).unwrap();
    assert_eq!(h.physical(), shared.physical());
    assert_eq!(m.stats().ownership.live_leases, 2);
    m.release(&mut h).unwrap(); assert!(m.validate(&shared));
    m.release(&mut shared).unwrap(); m.audit().unwrap(); m.shutdown().unwrap();
    assert_eq!(a.free_pages(), before);
}
#[test]
fn pin_defers_physical_release_until_unpin() {
    let mut a = allocator(); let before = a.free_pages();
    let mut m = H2Memory::<8, 32, 16>::new(&mut a);
    let mut h = m.allocate(FrameOwner::PageTable, AllocationConstraints::new(1)).unwrap();
    let mut pin = m.pin(&h).unwrap();
    m.release(&mut h).unwrap();
    assert_eq!(m.stats().frames.available_frames, before - 1);
    m.unpin(&mut pin).unwrap();
    assert_eq!(m.stats().frames.available_frames, before);
    m.shutdown().unwrap();
}
#[test]
fn owner_transition_is_checked() {
    let mut a = allocator(); let mut m = H2Memory::<8, 32, 8>::new(&mut a);
    let mut h = m.allocate(FrameOwner::Kernel, AllocationConstraints::new(1)).unwrap();
    assert_eq!(m.transition(&h, FrameOwner::Process(7), FrameOwner::Kernel), Err(H2Error::OwnershipMismatch));
    m.transition(&h, FrameOwner::Kernel, FrameOwner::PageTable).unwrap();
    assert_eq!(m.owner(&h).unwrap(), FrameOwner::PageTable);
    m.release(&mut h).unwrap(); m.shutdown().unwrap();
}
#[test]
fn stale_and_double_release_are_rejected() {
    let mut a = allocator(); let mut m = H2Memory::<8, 32, 8>::new(&mut a);
    let mut h = m.allocate(FrameOwner::Kernel, AllocationConstraints::new(1)).unwrap();
    m.release(&mut h).unwrap();
    assert_eq!(m.release(&mut h), Err(H2Error::StaleHandle));
    m.shutdown().unwrap();
}
#[test]
fn allocation_ceiling_rolls_back() {
    let mut a = allocator(); let before = a.free_pages();
    let mut m = H2Memory::<8, 32, 8>::new(&mut a);
    let result = m.allocate(FrameOwner::Kernel, AllocationConstraints { pages: 1, alignment: 4096, max_address: 0x1000 });
    assert_eq!(result, Err(H2Error::AddressLimit));
    assert_eq!(m.stats().frames.available_frames, before); m.audit().unwrap(); m.shutdown().unwrap();
}
#[test]
fn metadata_exhaustion_does_not_leak_frames() {
    let mut a = allocator(); let before = a.free_pages();
    let mut m = H2Memory::<8, 32, 1>::new(&mut a);
    let mut h = m.allocate(FrameOwner::Kernel, AllocationConstraints::new(1)).unwrap();
    assert_eq!(m.allocate(FrameOwner::Kernel, AllocationConstraints::new(1)), Err(H2Error::MetadataExhausted));
    m.release(&mut h).unwrap(); m.shutdown().unwrap(); assert_eq!(a.free_pages(), before);
}
