use crate::e3::vm::mission_f::inactive_tlb::DeferredTlb;

#[test]
fn inactive_root_invalidation_is_only_recorded() {
    let mut deferred = DeferredTlb::<4>::new();
    deferred.defer_page(0x4000);
    deferred.defer_page(0x5000);
    assert_eq!(deferred.snapshot().pages_pending, 2);
    assert!(!deferred.snapshot().full_flush_pending);
}
