use super::{
    d5_adapter,
    error::H4Error,
    lifecycle::Lifecycle,
    registry::Registry,
    teardown::H4Session,
    transaction,
    types::{ResourceIdentity, ResourceKind, SourceLeaseIdentity},
    validation,
};
use crate::{
    e3::vm::{
        backend::MockBackend,
        h2_frame_source::{H2FrameHandoff, H2FrameSource},
        space::{PageTableVm, VmConfig},
        table_store::TableStore,
        tlb::MockTlb,
    },
    frame_alloc::{FrameAllocator, FrameRange},
    h2::{AllocationConstraints, FrameOwner, H2Memory},
    h3::{H3Config, Priority, Reclaimer},
};

fn allocator(pages: u64) -> FrameAllocator<8, 32> {
    let mut value = FrameAllocator::new();
    value
        .add_range(FrameRange::new(0x20_0000, pages).unwrap())
        .unwrap();
    value
}

fn lifecycle_rejects_skipped_and_terminal_transitions() {
    let mut state = Lifecycle::Active;
    assert_eq!(
        state.transition(Lifecycle::Registered),
        Err(H4Error::InvalidTransition)
    );
    state.transition(Lifecycle::TeardownRequested).unwrap();
    state.transition(Lifecycle::Validated).unwrap();
    state.transition(Lifecycle::BackendDetached).unwrap();
    state.transition(Lifecycle::HandedOff).unwrap();
    state.transition(Lifecycle::RegistrationPending).unwrap();
    state.transition(Lifecycle::Registered).unwrap();
    state.transition(Lifecycle::ReclaimPending).unwrap();
    state.transition(Lifecycle::Reclaimed).unwrap();
    assert_eq!(
        state.transition(Lifecycle::Registered),
        Err(H4Error::InvalidTransition)
    );
}

fn registry_rejects_duplicate_identity_and_stale_generation() {
    let identity = ResourceIdentity {
        slot: 1,
        generation: 7,
        lease_id: 9,
        instance_id: 3,
        physical: 0x4000,
        pages: 1,
        source: None,
    };
    let mut registry = Registry::<1>::new();
    let id = registry
        .insert(
            identity,
            FrameOwner::PageTable,
            ResourceKind::E3PageTable,
            Lifecycle::RegistrationPending,
            1,
            0,
        )
        .unwrap();
    assert_eq!(
        registry.insert(
            identity,
            FrameOwner::PageTable,
            ResourceKind::E3PageTable,
            Lifecycle::RegistrationPending,
            1,
            0
        ),
        Err(H4Error::DuplicateResource)
    );
    registry.transition(id, Lifecycle::Registered).unwrap();
    registry.transition(id, Lifecycle::ReclaimPending).unwrap();
    registry.transition(id, Lifecycle::Reclaimed).unwrap();
    registry.audit().unwrap();
    registry.remove_reclaimed(id).unwrap();
    assert_eq!(registry.snapshot(id), Err(H4Error::StaleGeneration));
}

fn e3_consumes_source_ends_borrow_and_h3_reclaims_original_handles() {
    let mut physical = allocator(64);
    let free_before = physical.free_pages();
    let mut memory = H2Memory::<8, 32, 64>::new(&mut physical);
    let source = H2FrameSource::<8, 32, 64, 32>::new(&mut memory, FrameOwner::PageTable);
    let vm: PageTableVm<_, _, _, 32, 520> = PageTableVm::new(
        source,
        MockBackend::<32>::new(),
        MockTlb::new(),
        VmConfig::new(true, 52),
    )
    .unwrap();
    let handoff = match vm.into_h2_handoff() {
        Ok(value) => value,
        Err(_) => panic!("empty E3 VM must hand off its table handles"),
    };
    assert!(handoff.len() > 0);
    let mut invalid_config = H3Config::conservative();
    invalid_config.queue_capacity = 0;
    let failed_build = match H4Session::<8, 32, 64, 32>::from_handoff(handoff, invalid_config) {
        Ok(_) => panic!("invalid H3 configuration must not consume the handoff"),
        Err(failure) => failure,
    };
    assert_eq!(
        failed_build.error,
        H4Error::H3(crate::h3::H3Error::InvalidTransition)
    );
    let handoff = failed_build.handoff;
    let (memory_ref, owner, handles, source_generations, len) = handoff.into_parts();
    let first_slot = handles.iter().position(Option::is_some).unwrap();
    let mut original = ResourceIdentity::from_handle(handles[first_slot].as_ref().unwrap());
    original.source = Some(SourceLeaseIdentity {
        slot: first_slot,
        generation: source_generations[first_slot].unwrap(),
    });
    let handoff = H2FrameHandoff::from_parts(memory_ref, owner, handles, source_generations, len);
    let mut session =
        match H4Session::<8, 32, 64, 32>::from_handoff(handoff, H3Config::conservative()) {
            Ok(value) => value,
            Err(_) => panic!("validated E3 handoff must construct H3 session"),
        };
    session.register_pending().unwrap();
    assert_eq!(session.progress().registered, session.progress().resources);
    assert_eq!(session.resource_snapshot(0).unwrap().identity, original);
    session.audit().unwrap();
    let count = session.progress().resources;
    session.reclaim_all().unwrap();
    assert_eq!(session.progress().reclaimed, count);
    assert_eq!(
        session.transaction.stage,
        transaction::TransactionStage::Complete
    );
    session.reclaim_all().unwrap();
    assert_eq!(session.statistics().leases_relinquished, count);
    drop(session);
    memory.audit().unwrap();
    memory.shutdown().unwrap();
    assert_eq!(physical.free_pages(), free_before);
}

fn partial_backend_detachment_is_recoverable_without_losing_handles() {
    let mut physical = allocator(64);
    let mut memory = H2Memory::<8, 32, 64>::new(&mut physical);
    let source = H2FrameSource::<8, 32, 64, 32>::new(&mut memory, FrameOwner::PageTable);
    let mut store = TableStore::<_, 32>::new(source);
    let mut backend = MockBackend::<32>::new();
    store.allocate(&mut backend, 4).unwrap();
    store.allocate(&mut backend, 3).unwrap();
    backend.fail_releases(1, 1);
    let mut store = match store.into_h2_handoff(&mut backend) {
        Ok(_) => panic!("injected second backend release must fail"),
        Err((_error, store)) => store,
    };
    assert_eq!(store.backend_released_count(), 1);
    backend.clear_failures();
    let handoff = match store.into_h2_handoff(&mut backend) {
        Ok(value) => value,
        Err(_) => panic!("retry must skip the first detached record and finish"),
    };
    assert_eq!(handoff.len(), 2);
    let mut session =
        match H4Session::<8, 32, 64, 32>::from_handoff(handoff, H3Config::conservative()) {
            Ok(value) => value,
            Err(_) => panic!("retry handoff must remain valid"),
        };
    session.register_pending().unwrap();
    session.reclaim_all().unwrap();
    drop(session);
    memory.audit().unwrap();
    memory.shutdown().unwrap();
}
fn h3_registration_failure_returns_the_same_live_handle_for_retry() {
    let mut physical = allocator(8);
    let mut memory = H2Memory::<8, 32, 4>::new(&mut physical);
    let handle = memory
        .allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
        .unwrap();
    let identity = ResourceIdentity::from_handle(&handle);
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::conservative()).unwrap();
    let failure = reclaimer
        .register(handle, FrameOwner::Kernel, Priority::Normal, true)
        .unwrap_err();
    assert!(reclaimer.memory_stats().ownership.live_leases > 0);
    assert_eq!(failure.handle.slot(), identity.slot);
    assert_eq!(failure.handle.generation(), identity.generation);
    assert_eq!(failure.handle.lease_id(), identity.lease_id);
    assert_eq!(failure.handle.instance_id(), identity.instance_id);
    assert!(reclaimer.audit().is_ok());
    let id = reclaimer
        .register(
            failure.handle,
            FrameOwner::PageTable,
            Priority::Normal,
            true,
        )
        .unwrap();
    reclaimer.reclaim(id).unwrap();
    drop(reclaimer);
    memory.audit().unwrap();
    memory.shutdown().unwrap();
}

fn h3_rejects_pinned_and_referenced_resources_until_released() {
    let mut physical = allocator(8);
    let mut memory = H2Memory::<8, 32, 4>::new(&mut physical);
    let handle = memory
        .allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
        .unwrap();
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::conservative()).unwrap();
    let id = reclaimer
        .register(handle, FrameOwner::PageTable, Priority::Normal, true)
        .unwrap();
    reclaimer.retain(id).unwrap();
    assert_eq!(reclaimer.reclaim(id), Err(crate::h3::H3Error::Referenced));
    reclaimer.release_reference(id).unwrap();
    let pin = reclaimer.pin(id).unwrap();
    assert_eq!(reclaimer.reclaim(id), Err(crate::h3::H3Error::Pinned));
    reclaimer.unpin(pin).unwrap();
    reclaimer.reclaim(id).unwrap();
    drop(reclaimer);
    memory.audit().unwrap();
    memory.shutdown().unwrap();
}

fn h3_rollback_pending_is_recovered_through_existing_reclaimer() {
    let mut physical = allocator(32);
    let mut memory = H2Memory::<8, 32, 64>::new(&mut physical);
    let source = H2FrameSource::<8, 32, 64, 32>::new(&mut memory, FrameOwner::PageTable);
    let vm: PageTableVm<_, _, _, 32, 520> = PageTableVm::new(
        source,
        MockBackend::<32>::new(),
        MockTlb::new(),
        VmConfig::new(true, 52),
    )
    .unwrap();
    let handoff = match vm.into_h2_handoff() {
        Ok(value) => value,
        Err(_) => panic!("E3 teardown should hand off its H2 tables"),
    };
    let mut session =
        match H4Session::<8, 32, 64, 32>::from_handoff(handoff, H3Config::conservative()) {
            Ok(value) => value,
            Err(_) => panic!("H4 session should accept validated handoff"),
        };
    session.register_pending().unwrap();
    let h3_id = session.h3_ids[0].unwrap();
    let h4_id = session.h4_ids[0].unwrap();
    session
        .reclaimer
        .inject_rollback_pending_for_test(h3_id)
        .unwrap();
    assert_eq!(
        session.reclaim_all(),
        Err(H4Error::H3(crate::h3::H3Error::InvalidTransition))
    );
    assert_eq!(
        session.registry.get(h4_id).unwrap().lifecycle,
        Lifecycle::RecoveryPending
    );
    session.recover_resource(0).unwrap();
    session.reclaim_all().unwrap();
    assert_eq!(
        session.registry.get(h4_id).unwrap().lifecycle,
        Lifecycle::Reclaimed
    );
    drop(session);
    memory.audit().unwrap();
    memory.shutdown().unwrap();
}

fn d5_adapter_is_hard_disabled() {
    assert!(!d5_adapter::D5_INTEGRATION_ENABLED);
    assert_eq!(
        d5_adapter::require_h2_capability(),
        Err(H4Error::D5Deferred)
    );
}

fn ownership_validation_rejects_owner_mismatch() {
    let mut physical = allocator(8);
    let mut memory = H2Memory::<8, 32, 4>::new(&mut physical);
    let mut handle = memory
        .allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
        .unwrap();
    let identity = ResourceIdentity::from_handle(&handle);
    assert_eq!(
        validation::validate_handle(&memory, &handle, FrameOwner::Kernel),
        Err(H4Error::OwnerMismatch)
    );
    assert_eq!(identity.generation, handle.generation());
    assert_eq!(identity.lease_id, handle.lease_id());
    memory.release(&mut handle).unwrap();
    memory.audit().unwrap();
    memory.shutdown().unwrap();
}

pub fn run_all() {
    crate::e3::vm::h2_frame_source::run_h4_handoff_preflight_tests();
    lifecycle_rejects_skipped_and_terminal_transitions();
    registry_rejects_duplicate_identity_and_stale_generation();
    e3_consumes_source_ends_borrow_and_h3_reclaims_original_handles();
    partial_backend_detachment_is_recoverable_without_losing_handles();
    h3_registration_failure_returns_the_same_live_handle_for_retry();
    h3_rejects_pinned_and_referenced_resources_until_released();
    h3_rollback_pending_is_recovered_through_existing_reclaimer();
    d5_adapter_is_hard_disabled();
    ownership_validation_rejects_owner_mismatch();
}

#[cfg(test)]
#[test]
fn lifecycle_rejects_skipped_and_terminal_transitions_test() {
    lifecycle_rejects_skipped_and_terminal_transitions();
}

#[cfg(test)]
#[test]
fn registry_rejects_duplicate_identity_and_stale_generation_test() {
    registry_rejects_duplicate_identity_and_stale_generation();
}

#[cfg(test)]
#[test]
fn e3_consumes_source_ends_borrow_and_h3_reclaims_original_handles_test() {
    e3_consumes_source_ends_borrow_and_h3_reclaims_original_handles();
}

#[cfg(test)]
#[test]
fn partial_backend_detachment_is_recoverable_without_losing_handles_test() {
    partial_backend_detachment_is_recoverable_without_losing_handles();
}

#[cfg(test)]
#[test]
fn h3_registration_failure_returns_the_same_live_handle_for_retry_test() {
    h3_registration_failure_returns_the_same_live_handle_for_retry();
}

#[cfg(test)]
#[test]
fn h3_rejects_pinned_and_referenced_resources_until_released_test() {
    h3_rejects_pinned_and_referenced_resources_until_released();
}

#[cfg(test)]
#[test]
fn d5_adapter_is_hard_disabled_test() {
    d5_adapter_is_hard_disabled();
}

#[cfg(test)]
#[test]
fn ownership_validation_rejects_owner_mismatch_test() {
    ownership_validation_rejects_owner_mismatch();
}

#[cfg(test)]
#[test]
fn h3_rollback_pending_is_recovered_through_existing_reclaimer_test() {
    h3_rollback_pending_is_recovered_through_existing_reclaimer();
}
