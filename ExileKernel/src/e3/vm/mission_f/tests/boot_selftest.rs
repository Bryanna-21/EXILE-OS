//! Boot self-test helper: failure paths and verified success. The VM is a plain
//! inactive host object; nothing here writes CR3.
use super::{BORROWED, Vm, rw, vm};
use crate::e3::vm::mission_f::{
    boot_selftest::{SelfTestError, exercise_inactive_mapping},
    inactive_tlb::DeferredTlb,
};
use core::cell::RefCell;

const V: u64 = 0x4000;
const P: u64 = 0x9000;

fn run(
    v: &RefCell<Vm>,
    d: &mut DeferredTlb<4>,
    va: u64,
    pa: u64,
) -> Result<crate::e3::vm::mission_f::boot_selftest::SelfTestReport, SelfTestError> {
    exercise_inactive_mapping(
        |a, p, perms| v.borrow_mut().map_4k(a, p, perms, BORROWED).map_err(|_| ()),
        |a| v.borrow().translate(a).map(|t| t.physical).map_err(|_| ()),
        |a| v.borrow_mut().unmap_4k(a).map(|_| ()).map_err(|_| ()),
        d,
        va,
        pa,
        rw(),
    )
}

#[test]
fn success_is_verified_and_the_invalidation_is_only_deferred() {
    let v = RefCell::new(vm());
    let mut d = DeferredTlb::<4>::new();
    let r = run(&v, &mut d, V, P).unwrap();
    assert_eq!((r.virtual_address, r.physical_address), (V, P));
    assert_eq!(r.mapping_count_after, 0);
    assert_eq!(r.invalidations_deferred, 1);
    let v = v.borrow();
    assert_eq!(v.mapping_count(), 0);
    assert!(v.translate(V).is_err(), "really unmapped");
    assert_eq!(v.store.live(), 1, "tables pruned back to the root");
    assert_eq!(d.snapshot().pages_pending, 1);
}

#[test]
fn misaligned_inputs_touch_nothing() {
    let v = RefCell::new(vm());
    let mut d = DeferredTlb::<4>::new();
    assert_eq!(run(&v, &mut d, V + 1, P), Err(SelfTestError::Map));
    assert_eq!(run(&v, &mut d, V, P + 8), Err(SelfTestError::Map));
    assert_eq!(v.borrow().store.live(), 1);
    assert_eq!(d.snapshot().pages_pending, 0);
}

#[test]
fn map_failure_is_reported_and_leaves_state_consistent() {
    let v = RefCell::new(vm());
    v.borrow_mut().backend.fail_after_writes(0);
    let mut d = DeferredTlb::<4>::new();
    assert_eq!(run(&v, &mut d, V, P), Err(SelfTestError::Map));
    let v = v.borrow();
    assert_eq!(
        (v.mapping_count(), v.store.live(), v.ledger_len()),
        (0, 1, 0)
    );
    assert_eq!(
        d.snapshot().pages_pending,
        0,
        "nothing was mapped, nothing to invalidate"
    );
}

#[test]
fn unmap_failure_is_reported_and_the_invalidation_is_still_queued() {
    let v = RefCell::new(vm());
    let mut d = DeferredTlb::<4>::new();
    let r = exercise_inactive_mapping(
        |a, p, perms| v.borrow_mut().map_4k(a, p, perms, BORROWED).map_err(|_| ()),
        |a| v.borrow().translate(a).map(|t| t.physical).map_err(|_| ()),
        |_| Err(()),
        &mut d,
        V,
        P,
        rw(),
    );
    assert_eq!(r, Err(SelfTestError::Unmap));
    assert_eq!(v.borrow().mapping_count(), 1, "the mapping may still exist");
    assert_eq!(d.snapshot().pages_pending, 1);
}

#[test]
fn translation_mismatch_cleans_up_and_defers() {
    let v = RefCell::new(vm());
    let mut d = DeferredTlb::<4>::new();
    let r = exercise_inactive_mapping(
        |a, p, perms| v.borrow_mut().map_4k(a, p, perms, BORROWED).map_err(|_| ()),
        |_| Ok(0xdead_000),
        |a| v.borrow_mut().unmap_4k(a).map(|_| ()).map_err(|_| ()),
        &mut d,
        V,
        P,
        rw(),
    );
    assert_eq!(r, Err(SelfTestError::Mismatch));
    assert_eq!(v.borrow().mapping_count(), 0);
    assert_eq!(v.borrow().store.live(), 1);
    assert_eq!(d.snapshot().pages_pending, 1);
}

#[test]
fn translate_failure_with_failed_cleanup_is_reported_as_cleanup_failed() {
    let v = RefCell::new(vm());
    let mut d = DeferredTlb::<4>::new();
    let r = exercise_inactive_mapping(
        |a, p, perms| v.borrow_mut().map_4k(a, p, perms, BORROWED).map_err(|_| ()),
        |_| Err(()),
        |_| Err(()),
        &mut d,
        V,
        P,
        rw(),
    );
    assert_eq!(r, Err(SelfTestError::CleanupFailed));
    assert_eq!(v.borrow().mapping_count(), 1);
    assert_eq!(d.snapshot().pages_pending, 1);
}

#[test]
fn success_is_not_claimed_if_the_address_still_translates() {
    let v = RefCell::new(vm());
    let mut d = DeferredTlb::<4>::new();
    let r = exercise_inactive_mapping(
        |a, p, perms| v.borrow_mut().map_4k(a, p, perms, BORROWED).map_err(|_| ()),
        |_| Ok(P),
        |a| v.borrow_mut().unmap_4k(a).map(|_| ()).map_err(|_| ()),
        &mut d,
        V,
        P,
        rw(),
    );
    assert_eq!(r, Err(SelfTestError::StillMapped));
}

#[test]
fn a_failed_unmap_transaction_inside_the_selftest_leaves_explicit_vm_state() {
    let v = RefCell::new(vm());
    v.borrow_mut().store.frames_mut().fail_next_releases(1);
    let mut d = DeferredTlb::<4>::new();
    // The unmap closure reports failure because table release failed after commit.
    assert_eq!(run(&v, &mut d, V, P), Err(SelfTestError::Unmap));
    assert_eq!(
        v.borrow().health(),
        crate::e3::vm::space::VmHealth::CleanupPending
    );
    assert_eq!(d.snapshot().pages_pending, 1);
    v.borrow_mut().recover().unwrap();
    assert_eq!(v.borrow().store.live(), 1);
}
