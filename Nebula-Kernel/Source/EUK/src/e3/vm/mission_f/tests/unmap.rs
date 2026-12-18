//! unmap_4k transactions: leaf clear, parent pruning, flush, detached-table release.
use super::{BORROWED, Vm, assert_clean, root_entry, rw, vm};
use crate::e3::vm::{
    backend::PageTableMemory,
    space::{VmError, VmHealth},
    table_store::TableState,
};

const V: u64 = 0x4000;
const P: u64 = 0x9000;

fn mapped() -> Vm {
    let mut v = vm();
    v.map_4k(V, P, rw(), BORROWED).unwrap();
    assert_clean(&v, 4, 1);
    v
}

fn unmap_works(v: &mut Vm) {
    assert_eq!(v.translate(V + 0x10).unwrap().physical, P + 0x10);
    assert_eq!(v.unmap_4k(V).unwrap().physical_address, P);
    assert_clean(v, 1, 0);
}

#[test]
fn leaf_clear_failure_changes_nothing() {
    let mut v = mapped();
    v.backend.fail_after_writes(0);
    assert_eq!(v.unmap_4k(V), Err(VmError::Backend));
    assert_clean(&v, 4, 1);
    unmap_works(&mut v);
}

#[test]
fn page_invalidation_failure_restores_the_leaf_without_poisoning() {
    let mut v = mapped();
    v.tlb.fail = true;
    assert_eq!(v.unmap_4k(V), Err(VmError::TlbUncertain));
    // Restoring the identical leaf needs no flush: the VM is verified healthy.
    assert_clean(&v, 4, 1);
    assert_eq!(v.translate(V).unwrap().physical, P);
    v.tlb.fail = false;
    unmap_works(&mut v);
}

#[test]
fn failure_pruning_each_parent_link_restores_every_link() {
    // Writes: leaf clear, PT link, PD link, PDPT link.
    for step in 1..4 {
        let mut v = mapped();
        v.backend.fail_after_writes(step);
        assert_eq!(v.unmap_4k(V), Err(VmError::Backend), "step {step}");
        assert_clean(&v, 4, 1);
        assert_ne!(root_entry(&v, V), 0, "step {step}");
        unmap_works(&mut v);
    }
}

#[test]
fn restore_failure_poisons_and_keeps_the_mapping_recorded() {
    let mut v = mapped();
    // Leaf clear and PT-link clear succeed; the PD-link clear fails, and so does every
    // restore write afterwards.
    v.backend.fail_writes(2, 1000);
    assert_eq!(v.unmap_4k(V), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(
        v.mapping_count(),
        1,
        "not forgotten before the commit point"
    );
    assert_eq!(
        (
            v.store.live(),
            v.store.frames().live(),
            v.backend.table_count()
        ),
        (4, 4, 4)
    );
    assert_eq!(v.ledger_len(), 3, "leaf restore, PT-link restore, flush");
    assert_eq!(v.unmap_4k(V), Err(VmError::Poisoned));
    assert_eq!(v.map_4k(0x8000, P, rw(), BORROWED), Err(VmError::Poisoned));
    for _ in 0..3 {
        assert!(v.recover().is_err());
        assert_eq!((v.ledger_len(), v.store.live()), (3, 4));
    }
    v.backend.clear_failures();
    let r = v.recover().unwrap();
    assert_eq!((r.writes, r.flushes, r.releases), (2, 1, 0));
    assert_clean(&v, 4, 1);
    assert_eq!(v.recover().unwrap(), Default::default());
    unmap_works(&mut v);
}

#[test]
fn invalidation_failure_after_all_links_detached_restores_then_recovers() {
    let mut v = mapped();
    v.tlb.len = 63; // page invalidation succeeds, the full flush then fails
    assert_eq!(v.unmap_4k(V), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(v.mapping_count(), 1);
    assert_ne!(root_entry(&v, V), 0, "links restored and verified");
    assert_eq!((v.store.live(), v.store.frames().live()), (4, 4));
    v.tlb.len = 0;
    assert_eq!(v.recover().unwrap().flushes, 1);
    assert_clean(&v, 4, 1);
    unmap_works(&mut v);
}

#[test]
fn detached_table_release_failure_is_never_reported_as_success() {
    let mut v = mapped();
    v.store.frames_mut().fail_next_releases(1);
    assert_eq!(v.unmap_4k(V), Err(VmError::Table));
    assert_eq!(v.mapping_count(), 0, "mapping removal is committed");
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(v.ledger_len(), 1);
    assert_eq!((v.store.live(), v.store.frames().live()), (2, 2));
    assert_eq!(
        v.backend.table_count(),
        1,
        "its registration was already dropped"
    );
    let held = (0..48u64)
        .map(|i| 0x10_0000 + i * 4096)
        .filter(|p| v.store.ownership_state(*p) == Some(TableState::BackendReleased))
        .count();
    assert_eq!(held, 1);
    assert!(v.audit().is_err());
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::CleanupPending));
    v.recover().unwrap();
    assert_eq!(v.recover().unwrap(), Default::default());
    assert_clean(&v, 1, 0);
    v.map_4k(V, P, rw(), BORROWED).unwrap();
}

#[test]
fn detached_table_backend_release_failure_retains_registration() {
    let mut v = mapped();
    v.backend.fail_releases(0, 1);
    assert_eq!(v.unmap_4k(V), Err(VmError::Table));
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(
        (
            v.store.live(),
            v.backend.table_count(),
            v.store.frames().live()
        ),
        (2, 2, 2)
    );
    v.recover().unwrap();
    assert_clean(&v, 1, 0);
}

#[test]
fn cleanup_retry_failure_then_success_is_idempotent() {
    let mut v = mapped();
    v.store.frames_mut().fail_next_releases(4);
    assert_eq!(v.unmap_4k(V), Err(VmError::Table));
    assert_eq!(
        v.ledger_len(),
        3,
        "all three releases failed inside the transaction"
    );
    assert!(v.recover().is_err());
    // The fourth injected failure hits the first table; the other two succeed.
    assert_eq!(v.ledger_len(), 1);
    assert_eq!(v.store.frames().live(), 2);
    assert_eq!(v.recover().unwrap().releases, 1);
    assert_eq!(v.recover().unwrap(), Default::default());
    assert_eq!(v.store.frames().live(), 1, "no double free, no leak");
    assert_clean(&v, 1, 0);
}

#[test]
fn partially_pruned_hierarchy_keeps_shared_tables() {
    let mut v = mapped();
    v.map_4k(0x5000, 0xa000, rw(), BORROWED).unwrap();
    assert_clean(&v, 4, 2);
    // Only the leaf goes away: the PT still holds the second mapping.
    v.store.frames_mut().fail_next_releases(5);
    assert_eq!(v.unmap_4k(V).unwrap().physical_address, P);
    assert_clean(&v, 4, 1);
    assert_eq!(v.translate(0x5000).unwrap().physical, 0xa000);
}

#[test]
fn teardown_completes_owed_cleanup_before_releasing_the_root() {
    let mut v = mapped();
    v.store.frames_mut().fail_next_releases(1);
    assert_eq!(v.unmap_4k(V), Err(VmError::Table));
    v.teardown().unwrap();
    assert_eq!(
        (
            v.store.live(),
            v.store.frames().live(),
            v.backend.table_count()
        ),
        (0, 0, 0)
    );
    assert_eq!(v.teardown(), Err(VmError::AlreadyTornDown));
    assert_eq!(v.recover().unwrap(), Default::default());
}

#[test]
fn poisoned_vm_refuses_teardown_until_recovered() {
    let mut v = mapped();
    v.backend.fail_writes(2, 1000);
    assert_eq!(v.unmap_4k(V), Err(VmError::TlbUncertain));
    assert_eq!(v.teardown(), Err(VmError::Poisoned));
    assert_eq!((v.store.live(), v.store.frames().live()), (4, 4));
    v.backend.clear_failures();
    assert_eq!(
        v.teardown(),
        Err(VmError::MappingsRemain),
        "recovered, mapping still live"
    );
    assert_eq!(v.health(), VmHealth::Healthy);
    assert_clean(&v, 4, 1);
}
