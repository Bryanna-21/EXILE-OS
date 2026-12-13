//! `FrameSource` over H2 ownership, so a `PageTableVm` can draw its table and data
//! frames from the H2 manager instead of directly from the H1 allocator.
//!
//! Opt-in and inert: nothing in the default boot path constructs this type, and it
//! never touches CR3 or activates a root.
//!
//! Ownership rules:
//! * Every frame is one H2 allocation (one page) labelled with the `FrameOwner` given
//!   at construction. This source keeps the only handle; a `FrameLease` is a
//!   generation-checked name for that handle, never release authority by address.
//! * `release` returns the H2 handle first. If H2 refuses, the slot keeps the handle
//!   and the lease stays valid, so the caller can retry; nothing is discarded.
//! * A slot whose generation counter is exhausted is retired, never reused.
//! * Dropping this source with live leases abandons their H2 handles inside it; the
//!   owner must release every lease (or tear the VM down) first. `live()` reports them.
use super::frame_source::{FrameLease, FrameSource, FrameSourceError};
use crate::h2::{AllocationConstraints, FrameOwner, H2Error, H2FrameHandle, H2Memory};

// Exercise the same H2-backed adapters in the host harness; production runtime
// compilation remains separately gated by euk_vm_runtime.
#[cfg(test)]
#[path = "../../runtime/frame_ownership.rs"]
mod runtime_frame_ownership_tests;
#[cfg(test)]
#[path = "../../runtime/d5_frame_source.rs"]
mod runtime_d5_frame_source_tests;


struct Slot {
    handle: Option<H2FrameHandle>,
    generation: u32,
    retired: bool,
}

pub struct H2FrameSource<'m, 'a, const R: usize, const A: usize, const N: usize, const SLOTS: usize>
{
    memory: &'m mut H2Memory<'a, R, A, N>,
    owner: FrameOwner,
    slots: [Slot; SLOTS],
}

/// A consumed E3 frame source. It owns the original mutable H2Memory borrow and
/// the exact H2 handles removed from the source; it has no API to fabricate handles.
#[cfg(any(test, euk_h4, euk_h4_test))]
pub struct H2FrameHandoff<
    'm,
    'a,
    const R: usize,
    const A: usize,
    const N: usize,
    const SLOTS: usize,
> {
    memory: &'m mut H2Memory<'a, R, A, N>,
    owner: FrameOwner,
    handles: [Option<H2FrameHandle>; SLOTS],
    source_generations: [Option<u32>; SLOTS],
    len: usize,
}
#[allow(dead_code)] // The consume/rebuild API is exercised by H4's ownership integration tests.
#[cfg(any(test, euk_h4, euk_h4_test))]
impl<'m, 'a, const R: usize, const A: usize, const N: usize, const SLOTS: usize>
    H2FrameHandoff<'m, 'a, R, A, N, SLOTS>
{
    pub const fn owner(&self) -> FrameOwner {
        self.owner
    }
    pub const fn len(&self) -> usize {
        self.len
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        &'m mut H2Memory<'a, R, A, N>,
        FrameOwner,
        [Option<H2FrameHandle>; SLOTS],
        [Option<u32>; SLOTS],
        usize,
    ) {
        (
            self.memory,
            self.owner,
            self.handles,
            self.source_generations,
            self.len,
        )
    }
    pub(crate) fn from_parts(
        memory: &'m mut H2Memory<'a, R, A, N>,
        owner: FrameOwner,
        handles: [Option<H2FrameHandle>; SLOTS],
        source_generations: [Option<u32>; SLOTS],
        len: usize,
    ) -> Self {
        Self {
            memory,
            owner,
            handles,
            source_generations,
            len,
        }
    }
}

fn map_h2(error: H2Error) -> FrameSourceError {
    match error {
        H2Error::Allocator(e) => FrameSourceError::Allocator(e),
        H2Error::OutOfMemory => FrameSourceError::Exhausted,
        H2Error::MetadataExhausted => FrameSourceError::Capacity,
        H2Error::StaleHandle => FrameSourceError::Stale,
        H2Error::SlotGenerationExhausted
        | H2Error::LeaseIdExhausted
        | H2Error::InstanceIdExhausted => FrameSourceError::GenerationExhausted,
        _ => FrameSourceError::Ownership,
    }
}

impl<'m, 'a, const R: usize, const A: usize, const N: usize, const SLOTS: usize>
    H2FrameSource<'m, 'a, R, A, N, SLOTS>
{
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>, owner: FrameOwner) -> Self {
        Self {
            memory,
            owner,
            slots: core::array::from_fn(|_| Slot {
                handle: None,
                generation: 1,
                retired: false,
            }),
        }
    }

    pub const fn owner(&self) -> FrameOwner {
        self.owner
    }

    /// Frames this source currently owns through H2.
    pub fn live(&self) -> usize {
        self.slots.iter().filter(|s| s.handle.is_some()).count()
    }

    /// Read-only view of the H2 manager, for audits.
    pub fn memory(&self) -> &H2Memory<'a, R, A, N> {
        self.memory
    }

    /// Validates that the table-store ledger names every live source slot exactly once.
    /// H2 references must be singular and unpinned before ownership can be handed to H3.
    #[cfg(any(test, euk_h4, euk_h4_test))]
    pub(super) fn validate_handoff<I>(&self, expected: I, expected_count: usize) -> bool
    where
        I: Iterator<Item = FrameLease> + Clone,
    {
        if self.live() != expected_count {
            return false;
        }
        let mut seen = [false; SLOTS];
        for lease in expected {
            let index = lease.slot_index();
            if index >= SLOTS || seen[index] {
                return false;
            }
            seen[index] = true;
            let slot = &self.slots[index];
            if slot.generation != lease.generation() {
                return false;
            }
            let Some(handle) = slot.handle.as_ref() else {
                return false;
            };
            if handle.physical() != lease.physical() || !self.memory.validate(handle) {
                return false;
            }
            let Ok(snapshot) = self.memory.ownership_snapshot(handle) else {
                return false;
            };
            if snapshot.owner != self.owner
                || snapshot.references != 1
                || snapshot.pins != 0
                || snapshot.pages != 1
                || snapshot.physical != lease.physical()
            {
                return false;
            }
        }
        self.slots
            .iter()
            .enumerate()
            .all(|(i, slot)| slot.handle.is_some() == seen[i])
    }

    /// Called only after validate_handoff succeeds while the source is immutably borrowed.
    /// Consuming self moves, rather than clones or reconstructs, every genuine H2 handle.
    #[cfg(any(test, euk_h4, euk_h4_test))]
    pub(super) fn into_handoff_validated(self) -> H2FrameHandoff<'m, 'a, R, A, N, SLOTS> {
        let Self {
            memory,
            owner,
            slots,
        } = self;
        let source_generations =
            core::array::from_fn(|i| slots[i].handle.as_ref().map(|_| slots[i].generation));
        let handles = slots.map(|slot| slot.handle);
        let len = handles.iter().filter(|h| h.is_some()).count();
        H2FrameHandoff {
            memory,
            owner,
            handles,
            source_generations,
            len,
        }
    }
}

impl<const R: usize, const A: usize, const N: usize, const SLOTS: usize> FrameSource
    for H2FrameSource<'_, '_, R, A, N, SLOTS>
{
    fn allocate(&mut self) -> Result<FrameLease, FrameSourceError> {
        // The slot index must fit the lease's u16 before anything is allocated.
        let index = self
            .slots
            .iter()
            .take(u16::MAX as usize + 1)
            .position(|s| s.handle.is_none() && !s.retired)
            .ok_or(FrameSourceError::Capacity)?;
        let slot = u16::try_from(index).map_err(|_| FrameSourceError::Capacity)?;
        let handle = self
            .memory
            .allocate(self.owner, AllocationConstraints::new(1))
            .map_err(map_h2)?;
        let physical = handle.physical();
        let s = &mut self.slots[index];
        s.handle = Some(handle);
        Ok(FrameLease::new(slot, s.generation, physical))
    }

    fn validate(&self, lease: FrameLease) -> bool {
        self.slots.get(lease.slot_index()).is_some_and(|s| {
            s.generation == lease.generation()
                && s.handle.as_ref().is_some_and(|h| {
                    h.physical() == lease.physical()
                        && self.memory.validate(h)
                        && self.memory.owner(h) == Ok(self.owner)
                })
        })
    }

    fn release(&mut self, lease: FrameLease) -> Result<(), FrameSourceError> {
        let index = lease.slot_index();
        let s = self.slots.get_mut(index).ok_or(FrameSourceError::Stale)?;
        if s.generation != lease.generation() {
            return Err(FrameSourceError::Stale);
        }
        let handle = s.handle.as_mut().ok_or(FrameSourceError::Stale)?;
        if handle.physical() != lease.physical() {
            return Err(FrameSourceError::Stale);
        }
        // On error H2 leaves the handle active and unchanged, so the slot keeps it.
        self.memory.release(handle).map_err(map_h2)?;
        s.handle = None;
        match s.generation.checked_add(1) {
            Some(g) => s.generation = g,
            None => s.retired = true,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e3::vm::{
        backend::{MockBackend, PageTableMemory},
        space::{MapOwnership, PageTableVm, VmConfig, VmError, VmHealth},
        tlb::MockTlb,
    };
    use crate::frame_alloc::{FrameAllocator, FrameRange};
    use crate::page_perms::Perms;

    const BASE: u64 = 0x20_0000;

    fn allocator(pages: u64) -> FrameAllocator<8, 32> {
        let mut a = FrameAllocator::new();
        a.add_range(FrameRange::new(BASE, pages).unwrap()).unwrap();
        a
    }

    fn rw() -> Perms {
        Perms {
            read: true,
            write: true,
            execute: false,
            user: true,
        }
    }

    #[test]
    fn lease_lifecycle_rejects_stale_and_duplicate_release() {
        let mut a = allocator(8);
        let before = a.free_pages();
        {
            let mut m = H2Memory::<8, 32, 16>::new(&mut a);
            {
                let mut src = H2FrameSource::<8, 32, 16, 4>::new(&mut m, FrameOwner::PageTable);
                let l = src.allocate().unwrap();
                assert!(src.validate(l));
                assert_eq!(l.physical(), BASE);
                assert_eq!(src.live(), 1);
                src.release(l).unwrap();
                assert!(!src.validate(l), "released lease is stale");
                assert_eq!(src.release(l), Err(FrameSourceError::Stale));
                let l2 = src.allocate().unwrap();
                assert_ne!(
                    l.generation(),
                    l2.generation(),
                    "slot reuse bumps generation"
                );
                assert!(
                    !src.validate(l),
                    "an old lease never validates a new occupant"
                );
                src.release(l2).unwrap();
                assert_eq!(src.live(), 0);
            }
            m.audit().unwrap();
            m.shutdown().unwrap();
        }
        assert_eq!(a.free_pages(), before, "every frame returned to H1");
    }

    #[test]
    fn slot_capacity_is_checked_before_h2_is_touched() {
        let mut a = allocator(8);
        let mut m = H2Memory::<8, 32, 16>::new(&mut a);
        let mut src = H2FrameSource::<8, 32, 16, 2>::new(&mut m, FrameOwner::Process(7));
        let x = src.allocate().unwrap();
        let y = src.allocate().unwrap();
        assert_eq!(src.allocate(), Err(FrameSourceError::Capacity));
        assert_eq!(
            src.memory().stats().ownership.live_allocations,
            2,
            "the refused request allocated nothing"
        );
        src.release(x).unwrap();
        src.release(y).unwrap();
        assert_eq!(src.memory().stats().ownership.live_allocations, 0);
    }

    #[test]
    fn h2_exhaustion_is_reported_and_consumes_no_slot() {
        let mut a = allocator(2);
        let mut m = H2Memory::<8, 32, 16>::new(&mut a);
        let mut src = H2FrameSource::<8, 32, 16, 4>::new(&mut m, FrameOwner::PageTable);
        let x = src.allocate().unwrap();
        let y = src.allocate().unwrap();
        assert!(matches!(
            src.allocate(),
            Err(FrameSourceError::Allocator(_)) | Err(FrameSourceError::Exhausted)
        ));
        assert_eq!(
            src.live(),
            2,
            "a failed allocation leaves no half-owned slot"
        );
        src.release(x).unwrap();
        let z = src.allocate().expect("freed frame is allocatable again");
        src.release(y).unwrap();
        src.release(z).unwrap();
        assert_eq!(src.live(), 0);
    }

    #[test]
    fn metadata_exhaustion_in_h2_maps_to_capacity() {
        let mut a = allocator(8);
        let mut m = H2Memory::<8, 32, 1>::new(&mut a);
        let mut src = H2FrameSource::<8, 32, 1, 4>::new(&mut m, FrameOwner::PageTable);
        let x = src.allocate().unwrap();
        assert_eq!(src.allocate(), Err(FrameSourceError::Capacity));
        assert_eq!(src.live(), 1);
        src.release(x).unwrap();
    }

    #[test]
    fn lease_equality_is_not_instance_identity_so_ownership_state_decides() {
        let mut a1 = allocator(4);
        let mut a2 = allocator(4);
        let mut m1 = H2Memory::<8, 32, 8>::new(&mut a1);
        let mut m2 = H2Memory::<8, 32, 8>::new(&mut a2);
        let mut s1 = H2FrameSource::<8, 32, 8, 4>::new(&mut m1, FrameOwner::PageTable);
        let mut s2 = H2FrameSource::<8, 32, 8, 4>::new(&mut m2, FrameOwner::PageTable);
        let l1 = s1.allocate().unwrap();
        // Same slot, generation and address in two H2 instances: a lease carries no
        // instance identity (true of every FrameSource), so only ownership state decides.
        let l2 = s2.allocate().unwrap();
        assert_eq!(l1, l2, "leases carry no instance identity by themselves");
        s2.release(l2).unwrap();
        assert!(s1.validate(l1), "s1's own lease is still valid");
        assert!(!s2.validate(l1), "s2 no longer owns that slot");
        s1.release(l1).unwrap();
    }

    type Vm<'m, 'a> =
        PageTableVm<H2FrameSource<'m, 'a, 8, 32, 64, 32>, MockBackend<32>, MockTlb, 32, 32>;

    fn new_vm<'m, 'a>(m: &'m mut H2Memory<'a, 8, 32, 64>, owner: FrameOwner) -> Vm<'m, 'a> {
        let src = H2FrameSource::<8, 32, 64, 32>::new(m, owner);
        PageTableVm::new(
            src,
            MockBackend::new(),
            MockTlb::new(),
            VmConfig::new(true, 52),
        )
        .ok()
        .expect("vm over H2 frames")
    }

    #[test]
    fn page_table_vm_inherits_only_the_supervisor_kernel_half() {
        let mut allocator = allocator(32);
        let mut memory = H2Memory::<8, 32, 64>::new(&mut allocator);
        {
            let frames = H2FrameSource::<8, 32, 64, 32>::new(&mut memory, FrameOwner::Process(88));
            let mut template = [0u64; 512];
            template[0] = 0x1003; // transitional identity entry must not be inherited.
            template[256] = 0x2003; // supervisor kernel mapping.
            template[511] = 0x3001; // supervisor read-only mapping.
            let mut backend = MockBackend::<32>::new();
            backend.seed_table(0x1000, template).unwrap();
            let mut vm = PageTableVm::new(
                frames,
                backend,
                MockTlb::new(),
                VmConfig::new(true, 52).with_kernel_template_root(0x1000),
            )
            .ok()
            .expect("verified kernel template is copied during root construction");
            let root = vm.root.physical();
            assert_eq!(vm.backend.read_entry(root, 0), Ok(0));
            assert_eq!(vm.backend.read_entry(root, 256), Ok(0x2003));
            assert_eq!(vm.backend.read_entry(root, 511), Ok(0x3001));
            vm.teardown().unwrap();
        }
        memory.audit().unwrap();
        memory.shutdown().unwrap();
    }

    #[test]
    fn page_table_vm_runs_on_h2_frames_and_returns_everything() {
        let mut a = allocator(32);
        let before = a.free_pages();
        {
            let mut m = H2Memory::<8, 32, 64>::new(&mut a);
            {
                let mut vm = new_vm(&mut m, FrameOwner::Process(1));
                let data = vm.allocate_frame().unwrap();
                vm.map_4k(0x4000, data.physical(), rw(), MapOwnership::Owned(data))
                    .unwrap();
                assert_eq!(vm.translate(0x4000).unwrap().physical, data.physical());
                assert_eq!(vm.audit().unwrap().tables, 4);
                let page = vm.unmap_4k(0x4000).unwrap();
                match page.ownership {
                    MapOwnership::Owned(l) => vm.release_frame(l).unwrap(),
                    MapOwnership::Borrowed => panic!("owned mapping lost its lease"),
                }
                vm.teardown().unwrap();
                assert_eq!(vm.health(), VmHealth::Healthy);
                assert_eq!(vm.store.live(), 0);
            }
            assert_eq!(m.stats().ownership.live_allocations, 0);
            assert_eq!(m.stats().ownership.live_leases, 0);
            m.audit().unwrap();
            m.shutdown().unwrap();
        }
        assert_eq!(a.free_pages(), before);
    }

    #[test]
    fn h2_exhaustion_during_map_rolls_back_without_leaking() {
        // 3 frames: root + two intermediate tables; a map needs root + 3 tables.
        let mut a = allocator(3);
        let mut m = H2Memory::<8, 32, 64>::new(&mut a);
        {
            let mut vm = new_vm(&mut m, FrameOwner::PageTable);
            let tables_before = vm.store.live();
            let err = vm.map_4k(0x4000, 0x9000, rw(), MapOwnership::Borrowed);
            assert!(err.is_err(), "needs 3 more tables than H2 can supply");
            assert_eq!(vm.health(), VmHealth::Healthy, "clean rollback, no poison");
            assert_eq!(vm.mapping_count(), 0);
            assert_eq!(vm.store.live(), tables_before, "partial tables released");
            assert!(vm.translate(0x4000).is_err());
            assert_eq!(vm.audit().unwrap().tables, tables_before);
            vm.teardown().unwrap();
        }
        assert_eq!(
            m.stats().ownership.live_allocations,
            0,
            "every H2 allocation was returned after the failed transaction"
        );
        m.audit().unwrap();
        m.shutdown().unwrap();
    }

    #[test]
    fn configured_owner_is_reported_and_a_torn_down_vm_refuses_work() {
        let mut a = allocator(8);
        let mut m = H2Memory::<8, 32, 64>::new(&mut a);
        {
            let src = H2FrameSource::<8, 32, 64, 8>::new(&mut m, FrameOwner::Process(42));
            assert_eq!(src.owner(), FrameOwner::Process(42));
        }
        // A VM built over an H2 source uses it for the root, tables and data frames.
        let mut vm = new_vm(&mut m, FrameOwner::Process(9));
        let d = vm.allocate_frame().unwrap();
        assert!(vm.validate_data_frame(d));
        vm.release_frame(d).unwrap();
        vm.teardown().unwrap();
        assert_eq!(
            vm.map_4k(0x1000, 0x2000, rw(), MapOwnership::Borrowed),
            Err(VmError::Inactive)
        );
    }
}

#[cfg(any(test, euk_h4_test))]
mod h4_handoff_preflight_tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};

    fn allocator() -> FrameAllocator<8, 32> {
        let mut a = FrameAllocator::new();
        a.add_range(FrameRange::new(0x30_0000, 16).unwrap())
            .unwrap();
        a
    }

    pub(super) fn run() {
        duplicate_lease_and_stale_generation_are_rejected();
        shared_and_pinned_h2_allocations_are_rejected_without_consumption();
    }

    #[cfg(test)]
    #[test]
    fn duplicate_lease_and_stale_generation_test() {
        duplicate_lease_and_stale_generation_are_rejected();
    }
    fn duplicate_lease_and_stale_generation_are_rejected() {
        let mut a = allocator();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut a);
        let mut source = H2FrameSource::<8, 32, 16, 4>::new(&mut memory, FrameOwner::PageTable);
        let lease = source.allocate().unwrap();
        assert!(!source.validate_handoff([lease, lease].into_iter(), 2));
        source.release(lease).unwrap();
        let next = source.allocate().unwrap();
        assert_ne!(lease.generation(), next.generation());
        assert!(!source.validate_handoff([lease].into_iter(), 1));
        source.release(next).unwrap();
    }

    #[cfg(test)]
    #[test]
    fn shared_and_pinned_h2_allocations_test() {
        shared_and_pinned_h2_allocations_are_rejected_without_consumption();
    }
    fn shared_and_pinned_h2_allocations_are_rejected_without_consumption() {
        let mut a = allocator();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut a);
        let mut source = H2FrameSource::<8, 32, 16, 4>::new(&mut memory, FrameOwner::PageTable);
        let lease = source.allocate().unwrap();
        let handle = source.slots[lease.slot_index()].handle.as_ref().unwrap();
        let extra = source.memory.retain(handle).unwrap();
        assert!(!source.validate_handoff([lease].into_iter(), 1));
        let mut extra = extra;
        source.memory.release(&mut extra).unwrap();
        let guard = source
            .memory
            .pin(source.slots[lease.slot_index()].handle.as_ref().unwrap())
            .unwrap();
        assert!(!source.validate_handoff([lease].into_iter(), 1));
        let mut guard = guard;
        source.memory.unpin(&mut guard).unwrap();
        assert!(source.validate_handoff([lease].into_iter(), 1));
        source.release(lease).unwrap();
        source.memory.audit().unwrap();
        source.memory.shutdown().unwrap();
    }
}

#[cfg(euk_h4_test)]
pub(crate) fn run_h4_handoff_preflight_tests() {
    h4_handoff_preflight_tests::run();
}
