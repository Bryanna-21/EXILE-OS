//! TableStore ownership: allocation, lease validation, registration, release.
use crate::e3::vm::{
    backend::{BackendError, MockBackend, PageTableMemory},
    frame_source::{FrameSource, FrameSourceError, MockFrames},
    table_store::{StoreError, TableState, TableStore},
};

type Store = TableStore<MockFrames<8>, 4>;

fn store() -> Store {
    TableStore::new(MockFrames::new(0x1000))
}

#[test]
fn frame_allocation_failure_leaves_nothing_owned() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    s.frames_mut().fail_allocations(0, 1);
    assert_eq!(
        s.allocate(&mut b, 1),
        Err(StoreError::Frame(FrameSourceError::Exhausted))
    );
    assert_eq!(s.live(), 0);
    assert_eq!(s.pending_count(), 0);
    assert_eq!(s.frames().live(), 0);
    assert_eq!(b.table_count(), 0);
    assert!(
        s.allocate(&mut b, 1).is_ok(),
        "allocation works after the fault"
    );
}

#[test]
fn failed_lease_validation_returns_the_frame() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    s.frames().reject_validations(0, 1);
    assert_eq!(s.allocate(&mut b, 1), Err(StoreError::InvalidFrame));
    // The frame was recorded as owed before validation ran, then returned.
    assert_eq!(s.pending_count(), 0);
    assert_eq!(s.frames().live(), 0);
    assert_eq!(s.live(), 0);
    assert_eq!(
        b.table_count(),
        0,
        "an unvalidated lease is never registered"
    );
    assert!(s.check_invariants());
}

#[test]
fn failed_validation_with_failed_release_keeps_an_auditable_obligation() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    s.frames().reject_validations(0, 1);
    s.frames_mut().fail_next_releases(1);
    assert_eq!(s.allocate(&mut b, 1), Err(StoreError::CleanupPending));
    assert_eq!(s.pending_count(), 1);
    assert!(s.pending_contains(0x1000));
    assert_eq!(
        s.frames().live(),
        1,
        "the frame is still owned, not leaked silently"
    );
    assert_eq!(s.live(), 0);
    assert_eq!(b.table_count(), 0);
    assert!(s.check_invariants());
    // Retry succeeds, then repeats are no-ops (no double free).
    s.retry_pending(&mut b).unwrap();
    assert_eq!(s.pending_count(), 0);
    assert_eq!(s.frames().live(), 0);
    s.retry_pending(&mut b).unwrap();
    s.retry_pending(&mut b).unwrap();
    assert_eq!(s.frames().live(), 0);
    assert_eq!(s.stale_discharged(), 0);
}

#[test]
fn zeroing_failure_unregisters_and_returns_the_frame() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    b.fail_zeroes(0, 1);
    assert_eq!(
        s.allocate(&mut b, 2),
        Err(StoreError::Backend(BackendError::InjectedFailure))
    );
    assert_eq!(s.frames().live(), 0);
    assert_eq!(s.pending_count(), 0);
    assert_eq!(b.table_count(), 0);
    assert_eq!(s.live(), 0);
}

#[test]
fn zeroing_failure_with_failed_release_stays_pending_until_retry() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    b.fail_zeroes(0, 1);
    s.frames_mut().fail_next_releases(1);
    assert_eq!(s.allocate(&mut b, 2), Err(StoreError::CleanupPending));
    assert_eq!(
        (s.pending_count(), s.frames().live(), b.table_count()),
        (1, 1, 0)
    );
    s.retry_pending(&mut b).unwrap();
    assert_eq!((s.pending_count(), s.frames().live()), (0, 0));
}

#[test]
fn registration_capacity_failure_is_reported_and_cleaned() {
    let mut s = store();
    let mut b = MockBackend::<1>::new();
    s.allocate(&mut b, 1).unwrap();
    assert_eq!(
        s.allocate(&mut b, 1),
        Err(StoreError::Backend(BackendError::Capacity))
    );
    assert_eq!((s.live(), s.frames().live(), b.table_count()), (1, 1, 1));
}

#[test]
fn stale_or_mismatched_lease_cannot_register() {
    let mut f = MockFrames::<4>::new(0x1000);
    let a = f.allocate().unwrap();
    let c = f.allocate().unwrap();
    let mut b = MockBackend::<4>::new();
    assert_eq!(
        b.zero_table_owned(a.physical(), c),
        Err(BackendError::PhysicalMismatch)
    );
    // The raw path has no ownership proof at all on a hardware backend.
    assert_eq!(b.table_count(), 0);
    f.release(a).unwrap();
    assert!(!f.validate(a), "a released lease is stale");
}

#[test]
fn backend_release_failure_retains_registration_and_frame() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    let t = s.allocate(&mut b, 1).unwrap();
    b.fail_releases(0, 1);
    assert_eq!(
        s.release(&mut b, t),
        Err(StoreError::Backend(BackendError::InjectedFailure))
    );
    // Nothing was given up: still registered, still leased, token still valid.
    assert_eq!(
        s.ownership_state(t.physical()),
        Some(TableState::Registered)
    );
    assert!(b.is_registered(t.physical()));
    assert_eq!((s.live(), s.frames().live()), (1, 1));
    assert!(s.check_invariants());
    assert_eq!(s.release(&mut b, t), Ok(true));
    assert_eq!((s.live(), s.frames().live(), b.table_count()), (0, 0, 0));
    assert_eq!(
        s.release(&mut b, t),
        Err(StoreError::Stale),
        "no double release"
    );
}

#[test]
fn frame_release_failure_after_backend_release_records_progress() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    let t = s.allocate(&mut b, 1).unwrap();
    s.frames_mut().fail_next_releases(1);
    assert_eq!(
        s.release(&mut b, t),
        Err(StoreError::Frame(FrameSourceError::InjectedFailure))
    );
    assert_eq!(
        s.ownership_state(t.physical()),
        Some(TableState::BackendReleased)
    );
    assert!(!b.is_registered(t.physical()));
    assert_eq!((s.live(), s.frames().live()), (1, 1));
    // Retrying must not release the backend a second time.
    b.fail_releases(0, 1);
    assert_eq!(s.release(&mut b, t), Ok(true));
    assert_eq!((s.live(), s.frames().live()), (0, 0));
}

#[test]
fn release_all_attempts_every_table_and_is_idempotent() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    for level in [4, 3, 2] {
        s.allocate(&mut b, level).unwrap();
    }
    s.frames_mut().fail_next_releases(1);
    assert!(s.release_all(&mut b).is_err());
    assert_eq!(s.live(), 1, "all but the failed table were released");
    assert_eq!(s.frames().live(), 1);
    assert!(s.check_invariants());
    s.release_all(&mut b).unwrap();
    s.release_all(&mut b).unwrap();
    assert_eq!((s.live(), s.frames().live(), b.table_count()), (0, 0, 0));
}

#[test]
fn data_frame_discard_failure_is_recorded_once_and_retryable() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    let l = s.allocate_data_frame().unwrap();
    s.frames_mut().fail_next_releases(1);
    assert_eq!(
        s.discard_data_frame(l),
        Err(StoreError::Frame(FrameSourceError::InjectedFailure))
    );
    assert_eq!(s.pending_count(), 1);
    // A second discard of the same lease must not create a duplicate obligation.
    assert_eq!(s.discard_data_frame(l), Err(StoreError::CleanupPending));
    assert_eq!(s.pending_count(), 1);
    s.retry_pending(&mut b).unwrap();
    assert_eq!((s.pending_count(), s.frames().live()), (0, 0));
    assert!(!s.frames().validate(l));
}

#[test]
fn lease_already_released_elsewhere_is_discharged_not_double_freed() {
    let mut s = store();
    let mut b = MockBackend::<4>::new();
    let l = s.frames_mut().allocate().unwrap();
    s.frames_mut().fail_next_releases(1);
    assert!(s.discard_data_frame(l).is_err());
    assert_eq!(s.pending_count(), 1);
    // Someone else returns the lease; the retry must see it as already gone.
    s.frames_mut().release(l).unwrap();
    s.retry_pending(&mut b).unwrap();
    assert_eq!(s.pending_count(), 0);
    assert_eq!(s.stale_discharged(), 1, "the event stays auditable");
    assert_eq!(s.frames().live(), 0);
}

#[test]
fn bad_level_and_full_store_do_not_allocate() {
    let mut s = store();
    let mut b = MockBackend::<8>::new();
    assert_eq!(s.allocate(&mut b, 0), Err(StoreError::BadLevel));
    assert_eq!(s.allocate(&mut b, 5), Err(StoreError::BadLevel));
    for _ in 0..4 {
        s.allocate(&mut b, 1).unwrap();
    }
    assert_eq!(s.allocate(&mut b, 1), Err(StoreError::Full));
    assert_eq!(s.frames().live(), 4);
}
