//! F3 integration over REAL components (no injection wrappers): `FrameAllocator`,
//! `AllocatorFrameSource`, `MappedWindowBackend` (volatile access to a host heap
//! window), `InactiveRootTlb` and `PageTableVm`. Host/model-level evidence only.
use crate::e3::vm::{
    frame_source::AllocatorFrameSource,
    mission_f::{
        hardware::MappedWindowBackend, inactive_tlb::InactiveRootTlb,
        mapped_window::MappedPhysicalWindow,
    },
    space::{MapOwnership, PageTableVm, VmConfig, VmError, VmHealth},
};
use crate::frame_alloc::{FrameAllocator, FrameRange};
use crate::page_perms::Perms;
extern crate std;
use std::boxed::Box;

#[repr(align(4096))]
struct Page([u8; 4096]);

const PHYS: u64 = 0x0300_0000;
const CFG: VmConfig = VmConfig::new(true, 52);
type Vm<'a, const K: usize> = PageTableVm<
    AllocatorFrameSource<'a, 2, 16, K>,
    MappedWindowBackend<K>,
    InactiveRootTlb<8>,
    K,
    16,
>;

fn memory(pages: usize) -> Box<[Page]> {
    (0..pages).map(|_| Page([0xCC; 4096])).collect()
}
fn allocator(first: u64, pages: u64) -> FrameAllocator<2, 16> {
    let mut a = FrameAllocator::<2, 16>::new();
    a.add_range(FrameRange::new(first, pages).unwrap()).unwrap();
    a
}
fn backend<const K: usize>(mem: &mut [Page], phys: u64) -> MappedWindowBackend<K> {
    // SAFETY: `mem` is a live, page-aligned, writable buffer for the window at `phys`
    // that outlives the VM in every test.
    unsafe {
        let w = MappedPhysicalWindow::new(phys, mem.len() as u64 * 4096, mem.as_mut_ptr().cast())
            .unwrap();
        MappedWindowBackend::new(w)
    }
}
fn rw() -> Perms {
    Perms {
        read: true,
        write: true,
        execute: false,
        user: true,
    }
}
const V: u64 = 0x40_0000;
const P: u64 = 0x0900_0000;

#[test]
fn root_comes_from_the_allocator_and_is_zeroed_over_dirty_memory() {
    let mut mem = memory(16);
    let mut a = allocator(PHYS, 16);
    let b = backend::<8>(&mut mem, PHYS);
    let vm = Vm::<8>::new(
        AllocatorFrameSource::new(&mut a),
        b,
        InactiveRootTlb::new(),
        CFG,
    )
    .unwrap();
    let root = vm.root_physical();
    assert_eq!(root, PHYS, "lowest free frame of the real allocator");
    assert!(
        mem[0].0.iter().all(|x| *x == 0),
        "root frame zeroed before publication"
    );
    assert!(
        mem[1].0.iter().all(|x| *x == 0xCC),
        "other frames untouched"
    );
    assert_eq!(vm.health(), VmHealth::Healthy);
    drop(vm);
    // Dropping a VM does not free its frames: ownership is explicit, never implicit.
    assert_eq!(a.allocated_pages(), 1);
}

#[test]
fn full_lifecycle_returns_every_frame_exactly_once() {
    let mut mem = memory(16);
    let mut a = allocator(PHYS, 16);
    let b = backend::<8>(&mut mem, PHYS);
    {
        let mut vm = Vm::<8>::new(
            AllocatorFrameSource::new(&mut a),
            b,
            InactiveRootTlb::new(),
            CFG,
        )
        .unwrap();
        vm.map_4k(V, P, rw(), MapOwnership::Borrowed).unwrap();
        assert_eq!(vm.translate(V + 7).unwrap().physical, P + 7);
        assert_eq!(vm.audit().unwrap().tables, 4);
        // Four distinct table frames sit in four distinct, zero-initialised pages.
        let touched = mem
            .iter()
            .filter(|p| p.0.iter().any(|x| *x != 0xCC))
            .count();
        assert_eq!(touched, 4);
        vm.unmap_4k(V).unwrap();
        vm.teardown().unwrap();
        assert_eq!(vm.teardown(), Err(VmError::AlreadyTornDown));
        assert!(vm.tlb_mut().snapshot().full_flush_pending);
    }
    assert_eq!(a.allocated_pages(), 0);
    a.audit().unwrap();
    // Everything is allocatable again: no frame was lost.
    assert_eq!(a.free_pages(), 16);
}

#[test]
fn frame_outside_the_window_is_rejected_and_returned() {
    let mut mem = memory(4);
    // Allocator's lowest frame is one page BELOW the window.
    let mut a = allocator(PHYS - 4096, 8);
    let b = backend::<8>(&mut mem, PHYS);
    let e = Vm::<8>::new(
        AllocatorFrameSource::new(&mut a),
        b,
        InactiveRootTlb::new(),
        CFG,
    )
    .err()
    .expect("root outside the window must be refused");
    assert_eq!(e.pending_cleanup_count(), 0);
    assert_eq!(e.live_table_count(), 0);
    drop(e);
    assert_eq!(a.allocated_pages(), 0);
    a.audit().unwrap();
}

#[test]
fn allocator_exhaustion_mid_map_rolls_back_exactly() {
    let mut mem = memory(8);
    // Root + PDPT + PD, then the allocator is empty: the PT cannot be created.
    let mut a = allocator(PHYS, 3);
    let b = backend::<8>(&mut mem, PHYS);
    {
        let mut vm = Vm::<8>::new(
            AllocatorFrameSource::new(&mut a),
            b,
            InactiveRootTlb::new(),
            CFG,
        )
        .unwrap();
        assert!(vm.map_4k(V, P, rw(), MapOwnership::Borrowed).is_err());
        assert_eq!(vm.mapping_count(), 0);
        assert_eq!(vm.health(), VmHealth::Healthy);
        assert_eq!(vm.audit().unwrap().tables, 1);
        let root = vm.root_physical();
        for i in 0..512 {
            assert_eq!(
                vm.backend().read_entry(root, i).unwrap(),
                0,
                "partial links were rolled back"
            );
        }
        vm.teardown().unwrap();
    }
    assert_eq!(a.allocated_pages(), 0);
    a.audit().unwrap();
}

#[test]
fn lease_capacity_exhaustion_is_a_clean_refusal() {
    let mut mem = memory(16);
    let mut a = allocator(PHYS, 16);
    let b = backend::<2>(&mut mem, PHYS);
    {
        // Only two leases: the root and one more table.
        let mut vm = Vm::<2>::new(
            AllocatorFrameSource::new(&mut a),
            b,
            InactiveRootTlb::new(),
            CFG,
        )
        .unwrap();
        assert!(vm.map_4k(V, P, rw(), MapOwnership::Borrowed).is_err());
        assert_eq!(vm.health(), VmHealth::Healthy);
        assert_eq!(vm.audit().unwrap().tables, 1);
        vm.teardown().unwrap();
    }
    assert_eq!(a.allocated_pages(), 0);
}

#[test]
fn owned_frame_is_real_distinct_memory_and_cannot_be_released_twice() {
    let mut mem = memory(16);
    let mut a = allocator(PHYS, 16);
    let b = backend::<8>(&mut mem, PHYS);
    {
        let mut vm = Vm::<8>::new(
            AllocatorFrameSource::new(&mut a),
            b,
            InactiveRootTlb::new(),
            CFG,
        )
        .unwrap();
        let lease = vm.allocate_frame().unwrap();
        assert_ne!(lease.physical(), vm.root_physical());
        vm.map_4k(V, lease.physical(), rw(), MapOwnership::Owned(lease))
            .unwrap();
        assert_eq!(vm.release_frame(lease), Err(VmError::InvalidOwnership));
        let u = vm.unmap_4k(V).unwrap();
        assert_eq!(u.ownership, MapOwnership::Owned(lease));
        vm.release_frame(lease).unwrap();
        assert_eq!(vm.release_frame(lease), Err(VmError::InvalidOwnership));
        assert_eq!(
            vm.map_4k(V, lease.physical(), rw(), MapOwnership::Owned(lease)),
            Err(VmError::InvalidOwnership)
        );
        vm.teardown().unwrap();
    }
    assert_eq!(a.allocated_pages(), 0);
}
