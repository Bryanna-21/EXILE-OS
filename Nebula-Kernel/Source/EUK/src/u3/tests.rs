//! U3 host tests. They run against the REAL `FrameAllocator` (H1), `H2Memory`, U2
//! `KernelFrames`, journalled transactions and table walker, with page tables living in a fake
//! physical arena; deliberate corruption proves the audit fails closed.
use super::*;
use crate::e3::vm::tlb::{TlbError, TlbInvalidator};
use crate::frame_alloc::{FrameAllocator, FrameRange};
use crate::h2::H2Memory;
use crate::u2::boot_adapter::KernelFrames;
use crate::u2::mock::{ARENA_BASE, ARENA_BYTES, ArenaPhys};
use crate::u2::table_walk::{ADDR_MASK, P, RW, index, translate};

const PHYS_LIMIT: u64 = ARENA_BASE + ARENA_BYTES as u64;
const ROOT: u64 = ARENA_BASE;
const PDPT: u64 = ARENA_BASE + 0x1000;
const POOL_START: u64 = ARENA_BASE + 0x10000;

#[derive(Default)]
struct RecTlb {
    pages: Vec<u64>,
    fail: bool,
}
impl TlbInvalidator for RecTlb {
    fn invalidate_page(&mut self, va: u64) -> Result<(), TlbError> {
        if self.fail {
            return Err(TlbError::HardwareFault);
        }
        self.pages.push(va);
        Ok(())
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        Ok(())
    }
}

/// Arena memory whose Nth write (counted from now) fails exactly once, so rollback writes
/// after the injected failure succeed, as on real hardware with a transient fault.
struct Mem {
    inner: ArenaPhys,
    count: usize,
    fail_at: Option<usize>,
    fail_at_second: Option<usize>,
}
impl Mem {
    fn read_u64(&self, address: u64) -> Result<u64, crate::d5_address_space::MemError> {
        self.inner.read_u64(address)
    }
    fn write_u64(
        &mut self,
        address: u64,
        value: u64,
    ) -> Result<(), crate::d5_address_space::MemError> {
        self.inner.write_u64(address, value)
    }
    fn read_bytes(
        &self,
        address: u64,
        output: &mut [u8],
    ) -> Result<(), crate::d5_address_space::MemError> {
        self.inner.read_bytes(address, output)
    }
    fn write_bytes(
        &mut self,
        address: u64,
        input: &[u8],
    ) -> Result<(), crate::d5_address_space::MemError> {
        self.inner.write_bytes(address, input)
    }
    fn zero_page(&mut self, address: u64) -> Result<(), crate::d5_address_space::MemError> {
        self.inner.zero_page(address)
    }
}

impl crate::nebula_memory_contract::PhysicalMemory for Mem {
    fn read_u64(
        &self,
        address: crate::nebula_memory_contract::PhysAddr,
    ) -> Result<u64, crate::nebula_memory_contract::MemoryError> {
        self.inner
            .read_u64(address.get())
            .map_err(|_| crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed)
    }
    fn write_u64(
        &mut self,
        address: crate::nebula_memory_contract::PhysAddr,
        value: u64,
    ) -> Result<(), crate::nebula_memory_contract::MemoryError> {
        self.count += 1;
        if self.fail_at == Some(self.count) {
            self.fail_at = None;
            return Err(crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed);
        }
        if self.fail_at_second == Some(self.count) {
            self.fail_at_second = None;
            return Err(crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed);
        }
        self.inner
            .write_u64(address.get(), value)
            .map_err(|_| crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed)
    }
    fn read_bytes(
        &self,
        address: crate::nebula_memory_contract::PhysAddr,
        output: &mut [u8],
    ) -> Result<(), crate::nebula_memory_contract::MemoryError> {
        self.inner
            .read_bytes(address.get(), output)
            .map_err(|_| crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed)
    }
    fn write_bytes(
        &mut self,
        address: crate::nebula_memory_contract::PhysAddr,
        input: &[u8],
    ) -> Result<(), crate::nebula_memory_contract::MemoryError> {
        self.inner
            .write_bytes(address.get(), input)
            .map_err(|_| crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed)
    }
    fn zero_frame(
        &mut self,
        frame: crate::nebula_memory_contract::FrameAddr,
    ) -> Result<(), crate::nebula_memory_contract::MemoryError> {
        self.inner
            .zero_page(frame.get())
            .map_err(|_| crate::nebula_memory_contract::MemoryError::PhysicalAccessFailed)
    }
}
fn arena_with_root() -> Mem {
    let mut m = ArenaPhys::new();
    // PML4[286] -> PDPT, as the U2 template pre-creates it.
    m.poke(ROOT + 8 * 286, PDPT | P | RW);
    Mem {
        inner: m,
        count: 0,
        fail_at: None,
        fail_at_second: None,
    }
}

fn allocator(pages: u64) -> FrameAllocator<8, 8> {
    let mut fa = FrameAllocator::<8, 8>::new();
    fa.add_range(FrameRange::new(POOL_START, pages).unwrap())
        .unwrap();
    fa
}

/// Builds fa -> H2 -> KernelFrames -> StackVm in the caller's scope.
macro_rules! world {
    ($fa:ident, $own:ident, $kf:ident, $vm:ident, pages = $pages:expr, stack = $sb:expr, slots = $slots:expr) => {
        let mut $fa = allocator($pages);
        let mut $own = H2Memory::<8, 8, 32>::new(&mut $fa);
        let mut $kf = KernelFrames::new(&mut $own);
        let mut $vm = StackVm::new(
            arena_with_root(),
            RecTlb::default(),
            ROOT,
            Geometry::new($sb, $slots).unwrap(),
            &mut $kf,
            PHYS_LIMIT,
        )
        .unwrap();
    };
    ($fa:ident, $own:ident, $kf:ident, $vm:ident) => {
        world!($fa, $own, $kf, $vm, pages = 1024, stack = 16384, slots = 4);
    };
}

type Snap = (crate::h2::stats::OwnershipStats, u64, u64);
fn snap(vm: &mut StackVm<'_, '_, '_, Mem, RecTlb, 8, 8, 32>) -> Snap {
    let s = vm.h2_stats();
    (
        s.ownership,
        s.frames.allocated_frames,
        s.frames.available_frames,
    )
}

fn pte_slot(vm: &StackVm<'_, '_, '_, Mem, RecTlb, 8, 8, 32>, va: u64) -> u64 {
    let mut t = vm.root();
    for level in [3u32, 2, 1] {
        let e = vm.mem().read_u64(t + 8 * index(va, level)).unwrap();
        assert!(e & P != 0, "table missing at level {level}");
        t = e & ADDR_MASK;
    }
    t + 8 * index(va, 0)
}

#[test]
fn geometry_validation() {
    assert!(Geometry::new(16384, 4).is_ok());
    assert_eq!(Geometry::new(16383, 4), Err(Error::Geometry));
    assert_eq!(
        Geometry::new(8192, 4),
        Err(Error::Geometry),
        "below the kstack minimum"
    );
    assert_eq!(Geometry::new(16384, 0), Err(Error::Geometry));
    assert_eq!(Geometry::new(16384, 65), Err(Error::Geometry));
    assert_eq!(
        Geometry::new(4096 * 57, 2),
        Err(Error::Geometry),
        "journal bound"
    );
    assert_eq!(
        Geometry::new(4096 * 56, 64),
        Err(Error::Geometry),
        "span must fit one 2 MiB PT"
    );
    let g = Geometry::new(16384, 4).unwrap();
    assert_eq!(g.span(), 4 * (16384 + 4096));
    assert_eq!(g.base() % (2 << 20), 0);
}

#[test]
fn create_maps_stack_and_leaves_guard_unmapped() {
    world!(fa, own, kf, vm);
    let s = vm.create().unwrap();
    assert_eq!(s.base() - s.guard_base(), 4096);
    assert_eq!(s.top() - s.base(), 16384);
    assert_eq!(s.top() % 16, 0);
    assert!(s.is_active());
    let first = translate(vm.mem(), ROOT, s.base()).unwrap().phys;
    for i in 0..4u64 {
        let l = translate(vm.mem(), ROOT, s.base() + i * 4096).unwrap();
        assert_eq!(l.phys, first + i * 4096, "contiguous H2 frames");
        assert!(l.writable && l.nx && !l.any_user && l.page_size == 4096);
    }
    assert_eq!(
        translate(vm.mem(), ROOT, s.guard_base()),
        Err(crate::u2::Error::NotMapped)
    );
    assert_eq!(
        translate(vm.mem(), ROOT, s.top()),
        Err(crate::u2::Error::NotMapped)
    );
    vm.audit().unwrap();
}

#[test]
fn stacks_are_disjoint_and_have_their_own_guards() {
    world!(fa, own, kf, vm);
    let a = vm.create().unwrap();
    let b = vm.create().unwrap();
    assert!(
        a.top() <= b.guard_base() || b.top() <= a.guard_base(),
        "slots do not overlap"
    );
    let pa = translate(vm.mem(), ROOT, a.base()).unwrap().phys;
    let pb = translate(vm.mem(), ROOT, b.base()).unwrap().phys;
    assert!(pa + 16384 <= pb || pb + 16384 <= pa, "distinct frames");
    for s in [&a, &b] {
        assert_eq!(
            translate(vm.mem(), ROOT, s.guard_base()),
            Err(crate::u2::Error::NotMapped)
        );
    }
    vm.audit().unwrap();
}

#[test]
fn exhaustion_is_explicit_and_destroy_makes_room() {
    world!(fa, own, kf, vm, pages = 1024, stack = 16384, slots = 3);
    let mut v: Vec<VmStack> = (0..3).map(|_| vm.create().unwrap()).collect();
    assert_eq!(vm.create().unwrap_err(), Error::Exhausted);
    assert_eq!(vm.in_use(), 3);
    vm.destroy(&mut v[1]).unwrap();
    let again = vm.create().unwrap();
    assert_eq!(again.slot(), 1, "freed slot is reused");
    vm.audit().unwrap();
}

#[test]
fn destroy_unmaps_flushes_and_returns_frames_to_h2() {
    world!(fa, own, kf, vm);
    let mut s = vm.create().unwrap();
    let during = vm.h2_stats().ownership.live_allocations; // stack lease + the table chunk
    assert_eq!(during, 2);
    let (base, guard) = (s.base(), s.guard_base());
    vm.destroy(&mut s).unwrap();
    assert!(!s.is_active());
    assert_eq!(
        vm.h2_stats().ownership.live_allocations,
        during - 1,
        "stack lease returned to H2"
    );
    let flushed: Vec<u64> = vm.tlb().pages.clone();
    assert_eq!(
        flushed,
        (0..4).map(|i| base + i * 4096).collect::<Vec<_>>(),
        "invlpg per stack page, guard excluded"
    );
    assert!(!flushed.contains(&guard));
    for i in 0..4 {
        assert_eq!(
            translate(vm.mem(), ROOT, base + i * 4096),
            Err(crate::u2::Error::NotMapped)
        );
    }
    assert_eq!(vm.in_use(), 0);
    vm.audit().unwrap();
}

#[test]
fn stale_double_destroy_and_foreign_handles_are_rejected() {
    world!(fa, own, kf, vm);
    let mut s = vm.create().unwrap();
    vm.destroy(&mut s).unwrap();
    assert_eq!(
        vm.destroy(&mut s),
        Err(Error::StaleHandle),
        "double destroy"
    );

    // A handle from a second, independent VM instance.
    let mut fa2 = allocator(1024);
    let mut own2 = H2Memory::<8, 8, 32>::new(&mut fa2);
    let mut kf2 = KernelFrames::new(&mut own2);
    let mut vm2 = StackVm::new(
        arena_with_root(),
        RecTlb::default(),
        ROOT,
        Geometry::new(16384, 4).unwrap(),
        &mut kf2,
        PHYS_LIMIT,
    )
    .unwrap();
    let mut foreign = vm2.create().unwrap();
    let mut mine = vm.create().unwrap();
    assert_eq!(vm.destroy(&mut foreign), Err(Error::ForeignHandle));
    assert!(
        mine.is_active() && foreign.is_active(),
        "rejected handles stay valid"
    );
    vm.audit().unwrap();
    vm2.audit().unwrap();
    vm.destroy(&mut mine).unwrap();
}

#[test]
fn create_rolls_back_completely_when_h2_memory_runs_out() {
    // 70 pages: first stack = 4-page lease + a 64-page table chunk, leaving 2 pages.
    world!(fa, own, kf, vm, pages = 70, stack = 16384, slots = 4);
    let mut first = vm.create().unwrap();
    let before = (snap(&mut vm), vm.in_use(), vm.table_frames());
    assert!(matches!(vm.create(), Err(Error::Memory(_))));
    assert_eq!(
        (snap(&mut vm), vm.in_use(), vm.table_frames()),
        before,
        "nothing leaked by the failure"
    );
    vm.audit().unwrap();
    vm.destroy(&mut first).unwrap();
    let mut again = vm.create().unwrap();
    vm.destroy(&mut again).unwrap();
}

#[test]
fn create_rolls_back_ptes_tables_lease_and_slot_when_a_table_write_fails() {
    world!(fa, own, kf, vm);
    let mut keep = vm.create().unwrap();
    let before = (snap(&mut vm), vm.in_use(), vm.table_frames());
    let writes = vm.mem_mut().count;
    // Fail the next PTE write of the second stack (the PD/PT already exist).
    vm.mem_mut().fail_at = Some(writes + 2);
    assert!(matches!(vm.create(), Err(Error::Map(_))));
    assert_eq!(
        (snap(&mut vm), vm.in_use(), vm.table_frames()),
        before,
        "nothing leaked"
    );
    vm.audit().unwrap();
    // The surviving stack is intact and a retry works.
    let mut again = vm.create().unwrap();
    vm.audit().unwrap();
    vm.destroy(&mut again).unwrap();
    vm.destroy(&mut keep).unwrap();
}

#[test]
fn first_create_failure_returns_the_tables_it_allocated() {
    world!(fa, own, kf, vm);
    let before = (snap(&mut vm), vm.in_use(), vm.table_frames());
    let writes = vm.mem_mut().count;
    // PD and PT are being created; fail after they were linked.
    vm.mem_mut().fail_at = Some(writes + 3);
    assert!(vm.create().is_err());
    assert_eq!(vm.table_frames(), 0, "rolled-back tables returned");
    // Only the page-table chunk stays (owned by KernelFrames for reuse); no stack lease leaked.
    assert_eq!(
        (vm.h2_stats().ownership.live_allocations, vm.in_use()),
        (before.0.0.live_allocations + 1, before.1)
    );
    let mut s = vm.create().unwrap();
    vm.audit().unwrap();
    vm.destroy(&mut s).unwrap();
}

#[test]
fn create_rollback_failure_quarantines_slot_and_retains_h2_lease() {
    world!(fa, own, kf, vm);
    let allocations_before = vm.h2_stats().ownership.live_allocations;
    let writes = vm.mem_mut().count;

    // The third mapping write fails. The fourth write is rollback of the
    // journaled parent entry and also fails, producing U2 TableCorrupt.
    vm.mem_mut().fail_at = Some(writes + 3);
    vm.mem_mut().fail_at_second = Some(writes + 4);

    assert_eq!(
        vm.create().unwrap_err(),
        Error::Map(crate::u2::Error::TableCorrupt)
    );
    assert_eq!(vm.in_use(), 1, "quarantined slot must not be reused");
    assert_eq!(
        vm.h2_stats().ownership.live_allocations,
        allocations_before + 2,
        "quarantined stack lease and page-table backing must remain owned"
    );
    assert_eq!(
        vm.reclaim().unwrap(),
        0,
        "reclaim must not touch quarantine"
    );
    assert_eq!(vm.audit(), Err(Error::Verify), "audit must fail closed");
}

#[test]
fn destroy_rollback_failure_consumes_handle_and_quarantines_lease() {
    world!(fa, own, kf, vm);
    let mut stack = vm.create().unwrap();
    let allocations_before = vm.h2_stats().ownership.live_allocations;
    let writes = vm.mem_mut().count;

    // The second unmap write fails. The next write is rollback of the
    // first unmap, which also fails.
    vm.mem_mut().fail_at = Some(writes + 2);
    vm.mem_mut().fail_at_second = Some(writes + 3);

    assert_eq!(
        vm.destroy(&mut stack),
        Err(Error::Map(crate::u2::Error::TableCorrupt))
    );
    assert!(!stack.is_active(), "unsafe-to-use handle must be consumed");
    assert_eq!(vm.in_use(), 1, "quarantined slot must remain occupied");
    assert_eq!(
        vm.h2_stats().ownership.live_allocations,
        allocations_before,
        "quarantined stack lease must remain owned"
    );
    assert_eq!(
        vm.reclaim().unwrap(),
        0,
        "reclaim must not touch quarantine"
    );
    assert_eq!(vm.audit(), Err(Error::Verify), "audit must fail closed");
}

#[test]
fn failed_unmap_leaves_the_stack_mapped_and_usable() {
    world!(fa, own, kf, vm);
    let mut s = vm.create().unwrap();
    let writes = vm.mem_mut().count;
    vm.mem_mut().fail_at = Some(writes + 2);
    assert!(matches!(vm.destroy(&mut s), Err(Error::Map(_))));
    assert!(s.is_active());
    vm.audit().unwrap();
    vm.destroy(&mut s).unwrap();
    vm.audit().unwrap();
}

#[test]
fn tlb_failure_keeps_frames_until_reclaim_succeeds() {
    world!(fa, own, kf, vm);
    let mut s = vm.create().unwrap();
    let base_alloc = vm.h2_stats().ownership.live_allocations - 1; // without the stack lease
    vm.tlb_mut().fail = true;
    assert_eq!(vm.destroy(&mut s), Err(Error::PendingReclaim));
    assert!(!s.is_active(), "handle consumed once the PTEs are gone");
    assert_eq!(vm.pending(), 1);
    assert_eq!(
        vm.in_use(),
        1,
        "slot not reusable while a stale translation may exist"
    );
    assert_eq!(
        vm.h2_stats().ownership.live_allocations,
        base_alloc + 1,
        "frames NOT released yet"
    );
    assert_eq!(vm.reclaim(), Err(Error::PendingReclaim));
    vm.tlb_mut().fail = false;
    assert_eq!(vm.reclaim(), Ok(1));
    assert_eq!((vm.pending(), vm.in_use()), (0, 0));
    assert_eq!(vm.h2_stats().ownership.live_allocations, base_alloc);
    vm.audit().unwrap();
}

#[test]
fn window_must_start_empty() {
    let mut fa = allocator(1024);
    let mut own = H2Memory::<8, 8, 32>::new(&mut fa);
    let mut kf = KernelFrames::new(&mut own);
    let mut mem = arena_with_root().inner;
    // A pre-existing mapping inside the window is not ours to adopt.
    let pd = ARENA_BASE + 0x2000;
    let pt = ARENA_BASE + 0x3000;
    let va = Geometry::base_address() + 4096;
    mem.poke(PDPT + 8 * index(va, 2), pd | P | RW);
    mem.poke(pd + 8 * index(va, 1), pt | P | RW);
    mem.poke(pt + 8 * index(va, 0), (ARENA_BASE + 0x5000) | P | RW);
    let r = StackVm::new(
        Mem {
            inner: mem,
            count: 0,
            fail_at: None,
            fail_at_second: None,
        },
        RecTlb::default(),
        ROOT,
        Geometry::new(16384, 4).unwrap(),
        &mut kf,
        PHYS_LIMIT,
    );
    assert!(matches!(r, Err(Error::Verify)));
}

#[test]
fn churn_keeps_tables_bounded_and_guards_unmapped() {
    world!(fa, own, kf, vm, pages = 1024, stack = 16384, slots = 4);
    for round in 0..120 {
        let mut live: Vec<VmStack> = Vec::new();
        for _ in 0..(1 + round % 4) {
            live.push(vm.create().unwrap());
        }
        for s in &live {
            assert_eq!(
                translate(vm.mem(), ROOT, s.guard_base()),
                Err(crate::u2::Error::NotMapped)
            );
        }
        if round % 10 == 0 {
            vm.audit().unwrap();
        }
        for s in live.iter_mut() {
            vm.destroy(s).unwrap();
        }
    }
    assert!(
        vm.table_frames() <= 2,
        "one PD + one PT at most: {}",
        vm.table_frames()
    );
    assert_eq!(vm.in_use(), 0);
    vm.audit().unwrap();
}

#[test]
fn audit_detects_a_mapped_guard() {
    world!(fa, own, kf, vm);
    let s = vm.create().unwrap();
    let ea = pte_slot(&vm, s.base());
    let guard_ea = ea - 8; // PTE directly below the first stack page is the guard's
    let stack_pte = vm.mem().read_u64(ea).unwrap();
    vm.mem_mut()
        .inner
        .poke(guard_ea, (stack_pte & !1) | 1 /* P */);
    assert_eq!(vm.audit(), Err(Error::Verify));
}

#[test]
fn audit_detects_a_redirected_or_user_visible_stack_page() {
    world!(fa, own, kf, vm);
    let s = vm.create().unwrap();
    let ea = pte_slot(&vm, s.base() + 4096);
    let good = vm.mem().read_u64(ea).unwrap();

    vm.mem_mut().inner.poke(ea, good + 0x1000); // points at the wrong frame
    assert_eq!(vm.audit(), Err(Error::Verify));
    vm.mem_mut().inner.poke(ea, good | (1 << 2)); // user-accessible
    assert_eq!(vm.audit(), Err(Error::Verify));
    vm.mem_mut().inner.poke(ea, good & !(1 << 63)); // executable
    assert_eq!(vm.audit(), Err(Error::Verify));
    vm.mem_mut().inner.poke(ea, good);
    vm.audit().unwrap();
}

#[test]
fn audit_detects_a_leftover_mapping_in_a_free_slot() {
    world!(fa, own, kf, vm);
    let mut s = vm.create().unwrap();
    let ea = pte_slot(&vm, s.base());
    let saved = vm.mem().read_u64(ea).unwrap();
    vm.destroy(&mut s).unwrap();
    vm.mem_mut().inner.poke(ea, saved);
    assert_eq!(vm.audit(), Err(Error::Verify));
}

#[test]
fn everything_returns_to_h1_after_teardown() {
    let mut fa = allocator(1024);
    let before = fa.free_pages();
    {
        let mut own = H2Memory::<8, 8, 32>::new(&mut fa);
        let mut kf = KernelFrames::new(&mut own);
        {
            let mut vm = StackVm::new(
                arena_with_root(),
                RecTlb::default(),
                ROOT,
                Geometry::new(16384, 4).unwrap(),
                &mut kf,
                PHYS_LIMIT,
            )
            .unwrap();
            let mut a = vm.create().unwrap();
            let mut b = vm.create().unwrap();
            vm.destroy(&mut a).unwrap();
            vm.destroy(&mut b).unwrap();
            vm.audit().unwrap();
        }
        kf.release_all().unwrap();
        drop(kf);
        own.shutdown().unwrap();
    }
    assert_eq!(fa.free_pages(), before);
    fa.check_invariants().unwrap();
}
