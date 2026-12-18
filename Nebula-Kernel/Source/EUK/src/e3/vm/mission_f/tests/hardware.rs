//! Hardware backend: registration/release error propagation and VM parity with the
//! mock backend, over a real (host heap) window. No CR3 is touched.
use super::{BORROWED, CFG, FRAME_BASE, rw};
use crate::e3::vm::{
    backend::{BackendError, PageTableMemory},
    frame_source::{FrameSource, MockFrames},
    mission_f::{
        hardware::MappedWindowBackend,
        mapped_window::{MappedPhysicalWindow, WindowError},
    },
    space::{PageTableVm, VmError, VmHealth},
    table_store::{StoreError, TableStore},
    tlb::MockTlb,
};
extern crate std;

#[repr(align(4096))]
struct Page([u8; 4096]);

type HwVm = PageTableVm<MockFrames<48>, MappedWindowBackend<48>, MockTlb, 48, 1100>;

fn memory(pages: usize) -> std::boxed::Box<[Page]> {
    (0..pages).map(|_| Page([0xAA; 4096])).collect()
}

fn backend<const N: usize>(mem: &mut [Page], phys: u64) -> MappedWindowBackend<N> {
    // SAFETY: `mem` is a live, page-aligned, writable buffer of `mem.len()` pages that
    // stands in for the physical window `phys..`, and outlives the backend in each test.
    unsafe {
        let w = MappedPhysicalWindow::new(phys, mem.len() as u64 * 4096, mem.as_mut_ptr().cast())
            .unwrap();
        MappedWindowBackend::new(w)
    }
}

fn hw_vm(mem: &mut [Page]) -> HwVm {
    PageTableVm::new(
        MockFrames::new(FRAME_BASE),
        backend::<48>(mem, FRAME_BASE),
        MockTlb::new(),
        CFG,
    )
    .unwrap()
}

fn parity(v: &HwVm, tables: usize) {
    assert_eq!(v.store.live(), tables);
    assert_eq!(
        v.backend.registered_count(),
        tables,
        "backend registrations"
    );
    assert_eq!(v.store.frames().live(), tables, "frame ownership");
    assert!(v.store.check_invariants());
}

#[test]
fn raw_physical_registration_is_rejected() {
    let mut mem = memory(4);
    let mut b = backend::<4>(&mut mem, FRAME_BASE);
    assert_eq!(
        b.zero_table(FRAME_BASE),
        Err(BackendError::OwnershipRequired)
    );
    assert_eq!(b.registered_count(), 0);
}

#[test]
fn owned_registration_zeroes_before_publishing_and_rejects_misuse() {
    let mut mem = memory(4);
    let mut f = MockFrames::<4>::new(FRAME_BASE);
    let a = f.allocate().unwrap();
    let c = f.allocate().unwrap();
    let mut b = backend::<2>(&mut mem, FRAME_BASE);
    b.zero_table_owned(a.physical(), a).unwrap();
    assert!(mem[0].0.iter().take(4096).all(|x| *x == 0), "page zeroed");
    assert!(mem[1].0.iter().all(|x| *x == 0xAA), "neighbour untouched");
    assert_eq!(
        b.zero_table_owned(a.physical(), a),
        Err(BackendError::DuplicateTable)
    );
    assert_eq!(
        b.zero_table_owned(c.physical(), a),
        Err(BackendError::PhysicalMismatch)
    );
    b.zero_table_owned(c.physical(), c).unwrap();
    let d = f.allocate().unwrap();
    assert_eq!(
        b.zero_table_owned(d.physical(), d),
        Err(BackendError::Capacity)
    );
    assert!(!b.is_registered(d.physical()));
    assert_eq!(b.registered_count(), 2);
}

#[test]
fn registration_outside_the_window_fails_and_the_frame_is_returned() {
    let mut mem = memory(2);
    // Frames come from beyond the 2-page window.
    let mut s = TableStore::<_, 4>::new(MockFrames::<8>::new(FRAME_BASE));
    let mut b = backend::<4>(&mut mem, FRAME_BASE);
    s.allocate(&mut b, 4).unwrap();
    s.allocate(&mut b, 3).unwrap();
    assert_eq!(
        s.allocate(&mut b, 2),
        Err(StoreError::Backend(BackendError::InvalidAddress))
    );
    assert_eq!(
        (s.live(), s.frames().live(), b.registered_count()),
        (2, 2, 2)
    );
    assert_eq!(s.pending_count(), 0);
    let _ = WindowError::OutsideWindow;
}

#[test]
fn release_errors_are_reported_not_swallowed() {
    let mut mem = memory(4);
    let mut s = TableStore::<_, 4>::new(MockFrames::<4>::new(FRAME_BASE));
    let mut b = backend::<4>(&mut mem, FRAME_BASE);
    let t = s.allocate(&mut b, 1).unwrap();
    // Something else drops the registration: the backend cannot confirm the release.
    assert_eq!(b.release_table_checked(t.physical()), Ok(()));
    assert_eq!(
        b.release_table_checked(t.physical()),
        Err(BackendError::UnknownTable)
    );
    assert_eq!(
        s.release(&mut b, t),
        Err(StoreError::Backend(BackendError::UnknownTable))
    );
    // The record and the leased frame are retained: ownership is still auditable.
    assert_eq!((s.live(), s.frames().live()), (1, 1));
    assert!(s.check_invariants());
}

#[test]
fn full_cycle_keeps_backend_store_and_frames_in_parity() {
    let mut mem = memory(48);
    let mut v = hw_vm(&mut mem);
    parity(&v, 1);
    v.map_4k(0x4000, 0x9000, rw(), BORROWED).unwrap();
    parity(&v, 4);
    assert_eq!(v.translate(0x4abc).unwrap().physical, 0x9abc);
    // The mapping really landed in the window memory: the root's first PML4 slot is live.
    let root_index = (v.root_physical() - FRAME_BASE) as usize / 4096;
    let first = u64::from_le_bytes(mem[root_index].0[0..8].try_into().unwrap());
    assert_eq!(first & 1, 1);
    v.unmap_4k(0x4000).unwrap();
    parity(&v, 1);
    v.teardown().unwrap();
    assert_eq!(
        (
            v.store.live(),
            v.backend.registered_count(),
            v.store.frames().live()
        ),
        (0, 0, 0)
    );
}

#[test]
fn failure_recovery_over_the_hardware_backend() {
    let mut mem = memory(48);
    let mut v = hw_vm(&mut mem);
    v.store.frames_mut().fail_allocations(1, 1);
    assert_eq!(
        v.map_4k(0x4000, 0x9000, rw(), BORROWED),
        Err(VmError::Capacity)
    );
    parity(&v, 1);
    assert_eq!(v.health(), VmHealth::Healthy);

    v.map_4k(0x4000, 0x9000, rw(), BORROWED).unwrap();
    v.store.frames_mut().fail_next_releases(2);
    assert_eq!(v.unmap_4k(0x4000), Err(VmError::Table));
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(v.ledger_len(), 2);
    assert_eq!(v.store.live(), 3);
    // Unregistered while the frame release is still owed.
    assert_eq!(v.backend.registered_count(), 1);
    assert_eq!(v.store.frames().live(), 3);
    v.recover().unwrap();
    parity(&v, 1);
    assert_eq!(v.recover().unwrap(), Default::default());
}

#[test]
fn flush_failure_keeps_registered_tables_on_the_hardware_backend() {
    let mut mem = memory(48);
    let mut v = hw_vm(&mut mem);
    v.tlb.fail = true;
    assert_eq!(
        v.map_4k(0x4000, 0x9000, rw(), BORROWED),
        Err(VmError::TlbUncertain)
    );
    assert_eq!(v.health(), VmHealth::Poisoned);
    // Stale translations might still reach these tables: nothing was unregistered or freed.
    assert_eq!(v.backend.registered_count(), 4);
    assert_eq!(v.store.frames().live(), 4);
    v.tlb.fail = false;
    v.recover().unwrap();
    parity(&v, 1);
}

#[test]
fn released_table_frames_are_scrubbed_and_unreadable() {
    let mut mem = memory(4);
    let mut s = TableStore::<_, 4>::new(MockFrames::<4>::new(FRAME_BASE));
    let mut b = backend::<4>(&mut mem, FRAME_BASE);
    let t = s.allocate(&mut b, 1).unwrap();
    // Leave plausible-looking entries behind, as a table that was never unlinked cleanly.
    for i in [0usize, 7, 511] {
        b.write_entry(t.physical(), i, 0x0000_0000_dead_b007)
            .unwrap();
    }
    let page = ((t.physical() - FRAME_BASE) / 4096) as usize;
    assert_ne!(mem[page].0[0], 0, "entries are really in the window memory");
    assert_eq!(s.release(&mut b, t), Ok(true));
    assert!(
        mem[page].0.iter().all(|x| *x == 0),
        "frame returned to the allocator holds no stale entries"
    );
    assert_eq!(
        PageTableMemory::read_entry(&b, t.physical(), 0),
        Err(BackendError::UnknownTable),
        "a released table can no longer be read through the backend"
    );
    assert_eq!(
        PageTableMemory::write_entry(&mut b, t.physical(), 0, 1),
        Err(BackendError::UnknownTable),
        "nor written (use-after-free through the window is refused)"
    );
    assert!(
        mem[page].0.iter().all(|x| *x == 0),
        "refused write changed nothing"
    );
}

#[test]
fn failed_release_of_an_unregistered_frame_does_not_scrub_other_tables() {
    let mut mem = memory(4);
    let mut f = MockFrames::<4>::new(FRAME_BASE);
    let a = f.allocate().unwrap();
    let mut b = backend::<4>(&mut mem, FRAME_BASE);
    b.zero_table_owned(a.physical(), a).unwrap();
    b.write_entry(a.physical(), 3, 0x1234_5000).unwrap();
    // Releasing a physical address that was never registered must not touch memory.
    assert_eq!(
        b.release_table_checked(FRAME_BASE + 4096),
        Err(BackendError::UnknownTable)
    );
    assert_eq!(b.read_entry(a.physical(), 3), Ok(0x1234_5000));
    assert!(
        mem[1].0.iter().all(|x| *x == 0xAA),
        "unregistered page untouched"
    );
}
