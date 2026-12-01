//! 2 MiB map / split: rollback order, malformed parents, split cleanup failures.
use super::{Vm, assert_clean, root_entry, rw, vm};
use crate::e3::vm::{
    backend::PageTableMemory,
    geometry::{PageMode, indices},
    space::{VmError, VmHealth},
    table_store::TableState,
};

const V: u64 = 0x20_0000;
const P: u64 = 0x80_0000;

fn mapped() -> Vm {
    let mut v = vm();
    v.map_2m_borrowed(V, P, rw()).unwrap();
    assert_clean(&v, 3, 1);
    v
}

fn pd_slot(v: &Vm) -> (u64, usize) {
    // Walk the (known good) hierarchy for V to the PD entry that holds the 2 MiB leaf.
    let ix = indices(PageMode::FourLevel, V).unwrap();
    let pdpt = v.backend.read_entry(v.root_physical(), ix.pml4).unwrap() & 0x000f_ffff_ffff_f000;
    let pd = v.backend.read_entry(pdpt, ix.pdpt).unwrap() & 0x000f_ffff_ffff_f000;
    (pd, ix.pd)
}

fn retry_map(v: &mut Vm) {
    v.map_2m_borrowed(V, P, rw()).unwrap();
    assert_eq!(v.translate(V + 0x1234).unwrap().physical, P + 0x1234);
    assert_clean(v, 3, 1);
}

#[test]
fn map_2m_allocation_lease_and_zero_failures_roll_back_each_level() {
    for level in 0..2 {
        let mut v = vm();
        v.store.frames_mut().fail_allocations(level, 1);
        assert_eq!(v.map_2m_borrowed(V, P, rw()), Err(VmError::Capacity));
        assert_clean(&v, 1, 0);
        assert_eq!(root_entry(&v, V), 0);
        retry_map(&mut v);

        let mut v = vm();
        v.store.frames().reject_validations(level, 1);
        assert_eq!(v.map_2m_borrowed(V, P, rw()), Err(VmError::Capacity));
        assert_clean(&v, 1, 0);
        retry_map(&mut v);

        let mut v = vm();
        v.backend.fail_zeroes(level, 1);
        assert_eq!(v.map_2m_borrowed(V, P, rw()), Err(VmError::Capacity));
        assert_clean(&v, 1, 0);
        retry_map(&mut v);
    }
}

#[test]
fn map_2m_construction_failure_after_each_parent_link_rolls_back() {
    // Writes: root link, PDPT link, 2 MiB leaf.
    for step in 0..3 {
        let mut v = vm();
        v.backend.fail_after_writes(step);
        assert_eq!(
            v.map_2m_borrowed(V, P, rw()),
            Err(VmError::Backend),
            "step {step}"
        );
        assert_clean(&v, 1, 0);
        assert_eq!(root_entry(&v, V), 0, "step {step}");
        retry_map(&mut v);
    }
}

#[test]
fn map_2m_rollback_failure_poisons_and_retains_reachable_tables() {
    let mut v = vm();
    v.backend.fail_writes(1, 1000);
    assert_eq!(v.map_2m_borrowed(V, P, rw()), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_ne!(root_entry(&v, V), 0, "the PDPT link may still be live");
    assert_eq!(
        (
            v.store.live(),
            v.store.frames().live(),
            v.backend.table_count()
        ),
        (3, 3, 3)
    );
    assert_eq!(v.ledger_len(), 4, "unlink + flush + two releases owed");
    assert_eq!(v.map_2m_borrowed(V, P, rw()), Err(VmError::Poisoned));
    assert!(v.recover().is_err());
    assert_eq!((v.store.live(), v.ledger_len()), (3, 4));
    v.backend.clear_failures();
    let r = v.recover().unwrap();
    assert_eq!((r.writes, r.flushes, r.releases), (1, 1, 2));
    assert_clean(&v, 1, 0);
    assert_eq!(v.recover().unwrap(), Default::default());
    retry_map(&mut v);
}

#[test]
fn map_2m_invalidation_failure_keeps_tables_until_flush_succeeds() {
    let mut v = vm();
    v.tlb.fail = true;
    assert_eq!(v.map_2m_borrowed(V, P, rw()), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(root_entry(&v, V), 0, "unlink verified");
    assert_eq!((v.store.live(), v.store.frames().live()), (3, 3));
    assert_eq!(v.ledger_len(), 3);
    v.tlb.fail = false;
    assert_eq!(v.recover().unwrap().releases, 2);
    assert_clean(&v, 1, 0);
    retry_map(&mut v);
}

#[test]
fn malformed_parent_entries_take_the_abort_path() {
    let ix = indices(PageMode::FourLevel, 0x40_0000).unwrap();
    // Second 2 MiB region shares the PDPT/PD, so its walk goes through existing parents.
    let variants: [(&str, fn(u64) -> u64); 2] = [
        ("reserved bit", |good| good | (1 << 55)),
        ("table not owned by the store", |_| 0x7000_0007),
    ];
    for (label, corrupt) in variants {
        let mut v = mapped();
        let good = v.backend.read_entry(v.root_physical(), ix.pml4).unwrap();
        v.backend
            .corrupt(v.root_physical(), ix.pml4, corrupt(good))
            .unwrap();
        assert_eq!(
            v.map_2m_borrowed(0x40_0000, 0xa0_0000, rw()),
            Err(VmError::Malformed),
            "{label}"
        );
        assert_eq!(v.health(), VmHealth::Healthy, "{label}");
        assert_eq!((v.store.live(), v.mapping_count()), (3, 1), "{label}");
        v.backend.corrupt(v.root_physical(), ix.pml4, good).unwrap();
        v.map_2m_borrowed(0x40_0000, 0xa0_0000, rw()).unwrap();
        assert_clean(&v, 3, 2);
    }
}

#[test]
fn split_failure_stages_restore_the_huge_mapping() {
    // PT allocation, lease validation, zeroing.
    for stage in 0..3 {
        let mut v = mapped();
        match stage {
            0 => v.store.frames_mut().fail_allocations(0, 1),
            1 => v.store.frames().reject_validations(0, 1),
            _ => v.backend.fail_zeroes(0, 1),
        }
        assert_eq!(v.split_2m(V), Err(VmError::Capacity), "stage {stage}");
        assert_clean(&v, 3, 1);
        assert_eq!(v.translate(V + 0x1234).unwrap().physical, P + 0x1234);
    }
    // PT leaf write at the first and last entry, and the parent link write itself.
    for step in [0usize, 511, 512] {
        let mut v = mapped();
        v.backend.fail_after_writes(step);
        assert_eq!(v.split_2m(V), Err(VmError::Backend), "write {step}");
        assert_clean(&v, 3, 1);
        let (pd, ix) = pd_slot(&v);
        assert_ne!(
            v.backend.read_entry(pd, ix).unwrap() & (1 << 7),
            0,
            "still a huge entry"
        );
        v.split_2m(V).unwrap();
        assert_eq!(v.mapping_count(), 512);
        assert_eq!(v.audit().unwrap().leaves_4k, 512);
    }
}

#[test]
fn split_flush_failure_retains_the_new_table_and_poisons_until_recovered() {
    let mut v = mapped();
    v.tlb.fail = true;
    assert_eq!(v.split_2m(V), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    // The huge entry was restored and verified, but a stale translation could still
    // reach the PT, so the PT is neither unregistered nor freed.
    let (pd, ix) = pd_slot(&v);
    assert_ne!(v.backend.read_entry(pd, ix).unwrap() & (1 << 7), 0);
    assert_eq!(
        (
            v.store.live(),
            v.store.frames().live(),
            v.backend.table_count()
        ),
        (4, 4, 4)
    );
    assert_eq!(v.ledger_len(), 2, "flush + release of the PT");
    assert_eq!(v.mapping_count(), 1);
    assert_eq!(v.split_2m(V), Err(VmError::Poisoned));
    v.tlb.fail = false;
    let r = v.recover().unwrap();
    assert_eq!((r.writes, r.flushes, r.releases), (0, 1, 1));
    assert_clean(&v, 3, 1);
    v.split_2m(V).unwrap();
    assert_eq!(v.mapping_count(), 512);
}

#[test]
fn split_cleanup_failure_keeps_ownership_and_retries() {
    let mut v = mapped();
    v.backend.fail_after_writes(512);
    v.store.frames_mut().fail_next_releases(1);
    assert_eq!(v.split_2m(V), Err(VmError::Table));
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(v.mapping_count(), 1, "the huge mapping is untouched");
    assert_eq!(v.ledger_len(), 1);
    assert_eq!((v.store.live(), v.store.frames().live()), (4, 4));
    let owed = (0..48u64)
        .map(|i| 0x10_0000 + i * 4096)
        .filter(|p| v.store.ownership_state(*p) == Some(TableState::BackendReleased))
        .count();
    assert_eq!(owed, 1);
    assert_eq!(v.split_2m(V), Err(VmError::CleanupPending));
    v.recover().unwrap();
    v.recover().unwrap();
    assert_clean(&v, 3, 1);
}

#[test]
fn unmap_2m_failure_detaching_each_parent_link_restores_the_mapping() {
    // Writes: leaf clear, PD link clear, PDPT link clear.
    for step in 0..3 {
        let mut v = mapped();
        v.backend.fail_after_writes(step);
        assert_eq!(v.unmap_2m(V), Err(VmError::Backend), "step {step}");
        assert_clean(&v, 3, 1);
        assert_eq!(
            v.translate(V + 0x10).unwrap().physical,
            P + 0x10,
            "step {step}"
        );
        assert_eq!(v.unmap_2m(V).unwrap().physical_address, P);
        assert_clean(&v, 1, 0);
    }
}

#[test]
fn unmap_2m_invalidation_failure_after_all_links_detached_restores_and_poisons() {
    let mut v = mapped();
    // The per-page invalidation succeeds (fills the log); the full flush then fails.
    v.tlb.len = 63;
    assert_eq!(v.unmap_2m(V), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(v.mapping_count(), 1, "mapping not forgotten before commit");
    assert_ne!(root_entry(&v, V), 0, "parent links restored and verified");
    assert_eq!((v.store.live(), v.store.frames().live()), (3, 3));
    assert_eq!(v.unmap_2m(V), Err(VmError::Poisoned));
    v.tlb.len = 0;
    let r = v.recover().unwrap();
    assert_eq!(r.flushes, 1);
    assert_clean(&v, 3, 1);
    assert_eq!(v.translate(V).unwrap().physical, P);
    assert_eq!(v.unmap_2m(V).unwrap().physical_address, P);
    assert_clean(&v, 1, 0);
}

#[test]
fn unmap_2m_restore_failure_poisons_with_the_restores_owed() {
    let mut v = mapped();
    // Leaf and PD-link clears succeed; the PDPT-link clear fails and so does every
    // restore write afterwards.
    v.backend.fail_writes(2, 1000);
    assert_eq!(v.unmap_2m(V), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(v.mapping_count(), 1);
    assert_eq!((v.store.live(), v.store.frames().live()), (3, 3));
    assert_eq!(v.ledger_len(), 3, "leaf restore, PD-link restore, flush");
    assert!(v.recover().is_err());
    assert_eq!(v.ledger_len(), 3);
    v.backend.clear_failures();
    let r = v.recover().unwrap();
    assert_eq!((r.writes, r.flushes), (2, 1));
    assert_clean(&v, 3, 1);
    assert_eq!(v.translate(V).unwrap().physical, P);
}

#[test]
fn unmap_2m_release_failure_after_invalidation_keeps_the_ledger() {
    let mut v = mapped();
    v.store.frames_mut().fail_next_releases(1);
    assert_eq!(v.unmap_2m(V), Err(VmError::Table));
    assert_eq!(v.mapping_count(), 0, "mapping removal is committed");
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(v.ledger_len(), 1);
    assert_eq!((v.store.live(), v.store.frames().live()), (2, 2));
    assert_eq!(v.unmap_2m(V), Err(VmError::CleanupPending));
    assert!(v.audit().is_err(), "a detached table is not reachable");
    v.recover().unwrap();
    assert_eq!(v.recover().unwrap(), Default::default());
    assert_clean(&v, 1, 0);
}
