//! Mission F2 failure-injection tests.
//!
//! Every test asserts externally visible mappings AND internal ownership state:
//! mapping count, `TableStore` live count, backend registrations, frame-source
//! ownership, page-table entry contents, the recovery ledger, store-pending leases
//! and VM health. `assert_clean` is the "verified pre-operation state" check.
use crate::e3::vm::{
    backend::{MockBackend, PageTableMemory},
    frame_source::MockFrames,
    space::{MapOwnership, PageTableVm, VmConfig, VmHealth},
    tlb::MockTlb,
};
use crate::page_perms::Perms;

mod boot_selftest;
mod hardware;
mod huge_model;
mod huge_page;
mod hw_selftest;
mod inactive_tlb;
mod integration;
mod map;
mod protect;
mod root_policy;
mod sweep_model;
mod table_store;
mod unmap;

pub(super) type Vm = PageTableVm<MockFrames<48>, MockBackend<48>, MockTlb, 48, 1100>;
pub(super) const CFG: VmConfig = VmConfig::new(true, 52);
pub(super) const FRAME_BASE: u64 = 0x10_0000;

pub(super) fn vm() -> Vm {
    PageTableVm::new(
        MockFrames::new(FRAME_BASE),
        MockBackend::new(),
        MockTlb::new(),
        CFG,
    )
    .unwrap()
}

pub(super) fn rw() -> Perms {
    Perms {
        read: true,
        write: true,
        execute: false,
        user: true,
    }
}

pub(super) const BORROWED: MapOwnership = MapOwnership::Borrowed;

/// The exact ownership picture of a healthy VM holding `tables` page tables (root
/// included) and `mappings` mappings. Cross-checks four independent ledgers.
pub(super) fn assert_clean(vm: &Vm, tables: usize, mappings: usize) {
    assert_eq!(vm.health(), VmHealth::Healthy, "health");
    assert_eq!(vm.ledger_len(), 0, "recovery ledger");
    assert_eq!(vm.pending_cleanup_count(), 0, "store pending leases");
    assert_eq!(vm.outstanding_obligations(), 0, "obligations");
    assert_eq!(vm.mapping_count(), mappings, "mapping count");
    assert_eq!(vm.store.live(), tables, "TableStore live");
    assert_eq!(vm.backend.table_count(), tables, "backend registrations");
    assert_eq!(vm.store.frames().live(), tables, "frame-source ownership");
    assert!(vm.store.check_invariants(), "store invariants");
    assert_eq!(vm.audit().unwrap().tables, tables, "reachable tables");
}

/// Raw root entry for `v` (0 when no PDPT is linked).
pub(super) fn root_entry(vm: &Vm, v: u64) -> u64 {
    let ix =
        crate::e3::vm::geometry::indices(crate::e3::vm::geometry::PageMode::FourLevel, v).unwrap();
    vm.backend.read_entry(vm.root_physical(), ix.pml4).unwrap()
}
