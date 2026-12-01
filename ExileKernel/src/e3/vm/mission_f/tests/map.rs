//! map_4k transactions: every failure stage, rollback failure, retry, idempotency.
use super::{BORROWED, assert_clean, root_entry, rw, vm};
use crate::e3::vm::{
    backend::PageTableMemory,
    entry::Entry,
    space::{VmError, VmHealth},
    table_store::TableState,
};

const V: u64 = 0x4000;
const P: u64 = 0x9000;

fn retry_succeeds(v: &mut super::Vm) {
    v.map_4k(V, P, rw(), BORROWED).unwrap();
    assert_eq!(v.translate(V).unwrap().physical, P);
    assert_eq!(v.audit().unwrap().tables, 4);
}

#[test]
fn frame_allocation_failure_at_each_table_level_rolls_back() {
    for level in 0..3 {
        let mut v = vm();
        v.store.frames_mut().fail_allocations(level, 1);
        assert_eq!(
            v.map_4k(V, P, rw(), BORROWED),
            Err(VmError::Capacity),
            "level {level}"
        );
        assert_clean(&v, 1, 0);
        assert_eq!(
            root_entry(&v, V),
            0,
            "no link left in the root (level {level})"
        );
        assert!(v.translate(V).is_err());
        retry_succeeds(&mut v);
    }
}

#[test]
fn lease_validation_failure_at_each_table_level_rolls_back() {
    for level in 0..3 {
        let mut v = vm();
        v.store.frames().reject_validations(level, 1);
        assert_eq!(
            v.map_4k(V, P, rw(), BORROWED),
            Err(VmError::Capacity),
            "level {level}"
        );
        assert_clean(&v, 1, 0);
        assert_eq!(root_entry(&v, V), 0);
        retry_succeeds(&mut v);
    }
}

#[test]
fn table_zeroing_failure_at_each_level_rolls_back() {
    for level in 0..3 {
        let mut v = vm();
        v.backend.fail_zeroes(level, 1);
        assert_eq!(
            v.map_4k(V, P, rw(), BORROWED),
            Err(VmError::Capacity),
            "level {level}"
        );
        assert_clean(&v, 1, 0);
        assert_eq!(root_entry(&v, V), 0);
        retry_succeeds(&mut v);
    }
}

#[test]
fn ownership_registration_exhaustion_rolls_back_created_tables() {
    use crate::e3::vm::{
        backend::MockBackend, frame_source::MockFrames, space::PageTableVm, tlb::MockTlb,
    };
    // The backend can register the root plus one table only.
    let mut v: PageTableVm<MockFrames<8>, MockBackend<2>, MockTlb, 8, 8> = PageTableVm::new(
        MockFrames::new(0x20_0000),
        MockBackend::new(),
        MockTlb::new(),
        super::CFG,
    )
    .unwrap();
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::Capacity));
    assert_eq!(v.health(), VmHealth::Healthy);
    assert_eq!(
        (
            v.store.live(),
            v.backend.table_count(),
            v.store.frames().live()
        ),
        (1, 1, 1)
    );
    assert_eq!(v.mapping_count(), 0);
}

#[test]
fn parent_and_leaf_write_failures_roll_back_at_every_step() {
    // Writes in order: root link, PDPT link, PD link, leaf. Fail each in turn.
    for step in 0..4 {
        let mut v = vm();
        v.backend.fail_after_writes(step);
        assert_eq!(
            v.map_4k(V, P, rw(), BORROWED),
            Err(VmError::Backend),
            "step {step}"
        );
        assert_clean(&v, 1, 0);
        assert_eq!(root_entry(&v, V), 0, "step {step}: root link was cleared");
        assert!(v.translate(V).is_err());
        retry_succeeds(&mut v);
    }
}

#[test]
fn rollback_write_failure_poisons_and_retains_every_possibly_reachable_frame() {
    let mut v = vm();
    // Root link and PDPT link succeed; the PD link write fails, and every later write
    // (including the rollback unlinks) fails too.
    v.backend.fail_writes(2, 1000);
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(v.mapping_count(), 0);
    // Root->PDPT->PD are still linked, so all three created frames are retained.
    assert_ne!(root_entry(&v, V), 0, "the link may still be reachable");
    assert_eq!(v.store.live(), 4);
    assert_eq!(v.backend.table_count(), 4);
    assert_eq!(
        v.store.frames().live(),
        4,
        "no frame returned while reachable"
    );
    // Owed: 2 unlinks + flush + 3 releases (the PT was allocated but never linked).
    assert_eq!(v.ledger_len(), 6);
    // The poisoned VM cannot be mistaken for a healthy one.
    assert_eq!(v.map_4k(0x8000, P, rw(), BORROWED), Err(VmError::Poisoned));
    assert_eq!(v.unmap_4k(V), Err(VmError::Poisoned));
    // Recovery that fails changes nothing (idempotent), however often it is retried.
    for _ in 0..3 {
        assert!(v.recover().is_err());
        assert_eq!(v.ledger_len(), 6);
        assert_eq!((v.store.live(), v.store.frames().live()), (4, 4));
        assert_eq!(v.health(), VmHealth::Poisoned);
    }
    // Once the fault clears, recovery verifies the unlinks, flushes, then releases.
    v.backend.clear_failures();
    let report = v.recover().unwrap();
    assert_eq!((report.writes, report.flushes, report.releases), (2, 1, 3));
    assert_clean(&v, 1, 0);
    assert_eq!(root_entry(&v, V), 0);
    // Recovery is idempotent once healthy.
    assert_eq!(v.recover().unwrap(), Default::default());
    assert_clean(&v, 1, 0);
    retry_succeeds(&mut v);
}

#[test]
fn leaf_invalidation_failure_keeps_tables_until_flush_succeeds() {
    let mut v = vm();
    v.tlb.fail = true;
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::TlbUncertain));
    assert_eq!(v.health(), VmHealth::Poisoned);
    assert_eq!(v.mapping_count(), 0);
    // Writes were settled and verified, but the flush could not complete, so no
    // table frame may be reclaimed: stale translations might still reach them.
    assert_eq!(root_entry(&v, V), 0, "the unlink was applied and verified");
    assert_eq!(v.store.live(), 4);
    assert_eq!(v.store.frames().live(), 4);
    assert_eq!(v.backend.table_count(), 4);
    assert_eq!(v.ledger_len(), 4, "flush + three releases remain owed");
    assert!(v.recover().is_err(), "flush still failing");
    assert_eq!((v.store.live(), v.ledger_len()), (4, 4));
    v.tlb.fail = false;
    let report = v.recover().unwrap();
    assert_eq!((report.writes, report.flushes, report.releases), (0, 1, 3));
    assert_clean(&v, 1, 0);
    retry_succeeds(&mut v);
}

#[test]
fn rollback_release_failures_stay_owned_and_retry_to_completion() {
    let mut v = vm();
    v.backend.fail_after_writes(3); // leaf write fails after all three tables are linked
    v.store.frames_mut().fail_next_releases(2);
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::Table));
    // Reachability is known (unlinked + flushed): CleanupPending, not poisoned.
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(v.ledger_len(), 2);
    assert_eq!(v.mapping_count(), 0);
    assert_eq!(root_entry(&v, V), 0);
    assert_eq!(
        v.store.live(),
        3,
        "root + the two tables whose release failed"
    );
    assert_eq!(v.store.frames().live(), 3);
    // The failed tables kept their ownership records; their backend registration
    // was already dropped, which is recorded rather than repeated.
    let owed: usize = (0..48u64)
        .map(|i| 0x10_0000 + i * 4096)
        .filter(|p| v.store.ownership_state(*p) == Some(TableState::BackendReleased))
        .count();
    assert_eq!(owed, 2);
    assert_eq!(v.backend.table_count(), 1);
    assert_eq!(
        v.map_4k(0x8000, P, rw(), BORROWED),
        Err(VmError::CleanupPending)
    );
    assert_eq!(v.recover().unwrap().releases, 2);
    assert_clean(&v, 1, 0);
    assert_eq!(v.recover().unwrap(), Default::default());
    assert_eq!(v.store.frames().live(), 1, "no double free, no leak");
    retry_succeeds(&mut v);
}

#[test]
fn backend_release_failure_during_rollback_retains_registration() {
    let mut v = vm();
    v.backend.fail_after_writes(3);
    v.backend.fail_releases(0, 1);
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::Table));
    assert_eq!(v.health(), VmHealth::CleanupPending);
    assert_eq!(v.ledger_len(), 1);
    assert_eq!(v.store.live(), 2);
    // The table whose unregistration failed is still registered AND still leased.
    assert_eq!(v.backend.table_count(), 2);
    assert_eq!(v.store.frames().live(), 2);
    v.recover().unwrap();
    assert_clean(&v, 1, 0);
}

#[test]
fn repeated_cleanup_failures_then_success_are_idempotent() {
    let mut v = vm();
    v.backend.fail_after_writes(3);
    v.store.frames_mut().fail_next_releases(5);
    assert_eq!(v.map_4k(V, P, rw(), BORROWED), Err(VmError::Table));
    // The transaction's own cleanup consumed 3 failures (one per table); 2 remain.
    assert_eq!(v.ledger_len(), 3);
    // Each recover attempts every owed release: two fail, one succeeds.
    assert!(v.recover().is_err());
    assert_eq!(v.ledger_len(), 2);
    assert_eq!(v.store.frames().live(), 3);
    // The fault is exhausted: the retry finishes, and a further retry is a no-op.
    assert_eq!(v.recover().unwrap().releases, 2);
    assert_eq!(v.recover().unwrap(), Default::default());
    assert_clean(&v, 1, 0);
}

#[test]
fn guard_overlap_and_permission_rejections_create_no_tables() {
    let mut v = vm();
    v.reserve_guard(0x8000, 0x9000).unwrap();
    assert_eq!(v.map_4k(0x8000, P, rw(), BORROWED), Err(VmError::Guarded));
    assert_clean(&v, 1, 0);
    v.map_4k(V, P, rw(), BORROWED).unwrap();
    assert_eq!(v.map_4k(V, 0xa000, rw(), BORROWED), Err(VmError::Overlap));
    assert_clean(&v, 4, 1);
}

#[test]
fn malformed_parent_runs_the_abort_path_without_losing_state() {
    let mut v = vm();
    v.map_4k(V, P, rw(), BORROWED).unwrap();
    // Point the root entry at a frame the store does not own.
    let ix =
        crate::e3::vm::geometry::indices(crate::e3::vm::geometry::PageMode::FourLevel, V).unwrap();
    let good = v.backend.read_entry(v.root_physical(), ix.pml4).unwrap();
    let bogus = Entry::table(0x7000_0000, true).unwrap().raw();
    v.backend
        .corrupt(v.root_physical(), ix.pml4, bogus)
        .unwrap();
    assert_eq!(
        v.map_4k(0x5000, 0xa000, rw(), BORROWED),
        Err(VmError::Malformed)
    );
    assert_eq!(v.health(), VmHealth::Healthy);
    assert_eq!((v.store.live(), v.mapping_count()), (4, 1));
    v.backend.corrupt(v.root_physical(), ix.pml4, good).unwrap();
    v.map_4k(0x5000, 0xa000, rw(), BORROWED).unwrap();
    assert_eq!(v.mapping_count(), 2);
    assert_clean(&v, 4, 2);
}
