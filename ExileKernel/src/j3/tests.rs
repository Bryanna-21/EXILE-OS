use super::*;
use crate::{
    e2::device_id::{BusKind, DeviceId},
    i1::{bar::BarSet, device::DeviceTable},
    irq::{self, IrqTable},
    j1::{
        self,
        handle::InterruptHandle,
        identity::HolderId,
        request::{DeliveryMode, InterruptRequest},
    },
    j2::{self, request::BindRequest},
};

fn device() -> DeviceId {
    DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap()
}
fn owner() -> CompletionOwner {
    CompletionOwner::new(900).unwrap()
}

struct Setup {
    j1: j1::registry::InterruptRegistry<8, 16>,
    irq: IrqTable,
    j2: j2::registry::BindingRegistry<8>,
    lease: InterruptHandle,
    binding: j2::handle::BindingHandle,
    coordinator: DeliveryCoordinator<8, 4>,
    vectors: [u8; 2],
}
fn setup(handler: irq::Handler) -> Setup {
    let dev = device();
    let mut devices = DeviceTable::<4>::new();
    devices.register(dev, BarSet::new()).unwrap();
    let mut j1 = j1::registry::InterruptRegistry::new(21).unwrap();
    let lease = j1
        .reserve(
            InterruptRequest {
                device: dev,
                holder: HolderId::new(77).unwrap(),
                mode: DeliveryMode::Msix,
                vectors: 2,
            },
            &devices,
        )
        .unwrap();
    let irq = IrqTable::new();
    let mut j2 = j2::registry::BindingRegistry::new(22).unwrap();
    let binding = j2
        .bind(
            &mut j1,
            &lease,
            &devices,
            &irq,
            BindRequest { handler, cookie: 9 },
        )
        .unwrap();
    let list = j2.vectors(&binding).unwrap();
    let vectors = [list.get(0).unwrap().vector, list.get(1).unwrap().vector];
    Setup {
        j1,
        irq,
        j2,
        lease,
        binding,
        coordinator: DeliveryCoordinator::new(33, DeliveryPolicy::new(100, 8).unwrap()).unwrap(),
        vectors,
    }
}
fn request(vector: u8, sequence: u64, deadline: u64) -> DeliveryRequest {
    DeliveryRequest::new(vector, sequence, deadline, owner())
}
fn admit(s: &mut Setup, vector_index: usize, sequence: u64, now: u64) -> DeliveryHandle {
    let vector = s.vectors[vector_index];
    s.coordinator
        .admit(
            &s.j2,
            &s.binding,
            &s.irq,
            request(vector, sequence, now + 50),
            now,
        )
        .unwrap()
}
struct TestSoftwareController;
impl irq::InterruptController for TestSoftwareController {
    fn name(&self) -> &'static str {
        "J3 test-only software controller"
    }
    fn is_spurious(&mut self, _: u8) -> bool {
        false
    }
    fn eoi(&mut self, _: u8) {}
    fn mask(&mut self, _: u8) -> core::result::Result<(), irq::ControllerError> {
        Ok(())
    }
    fn unmask(&mut self, _: u8) -> core::result::Result<(), irq::ControllerError> {
        Ok(())
    }
}

fn dispatch_with<const N: usize, const Q: usize>(
    coordinator: &mut DeliveryCoordinator<N, Q>,
    j2: &j2::registry::BindingRegistry<8>,
    binding: &j2::handle::BindingHandle,
    irq_table: &IrqTable,
    h: &DeliveryHandle,
    now: u64,
) -> DispatchOutcome {
    let index = h.id().slot() as usize;
    let vector = coordinator.slots[index].record.unwrap().identity.vector;
    coordinator
        .begin_irq_delivery(h, j2, binding, irq_table, now - 1)
        .unwrap();
    let irq_outcome = irq::dispatch(irq_table, &mut TestSoftwareController, vector);
    coordinator
        .record_irq_outcome(h, j2, binding, irq_table, irq_outcome, now)
        .unwrap()
}

fn dispatch(s: &mut Setup, h: &DeliveryHandle, now: u64) -> DispatchOutcome {
    dispatch_with(
        &mut s.coordinator,
        &s.j2,
        &s.binding,
        &s.irq,
        h,
        now,
    )
}

#[test]
fn admits_only_a_live_j2_bound_vector() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::Admitted));
    assert_eq!(s.coordinator.in_flight(), 1);
    assert!(s.coordinator.audit().is_clean());
}

#[test]
fn rejects_exception_and_reserved_vectors() {
    let mut s = setup(mock::handled);
    assert_eq!(
        s.coordinator
            .admit(&s.j2, &s.binding, &s.irq, request(0x10, 1, 50), 10),
        Err(J3Error::InvalidVector)
    );
    assert_eq!(
        s.coordinator
            .admit(&s.j2, &s.binding, &s.irq, request(0xF0, 2, 50), 10),
        Err(J3Error::InvalidVector)
    );
}

#[test]
fn rejects_duplicate_active_delivery_identity() {
    let mut s = setup(mock::handled);
    let _first = admit(&mut s, 0, 9, 10);
    assert_eq!(
        s.coordinator
            .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 9, 70), 20),
        Err(J3Error::DuplicateIdentity)
    );
}

#[test]
fn handler_unavailable_after_j2_unregister_is_rejected() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 10)
        .unwrap();
    s.j2.unregister(&s.binding, &mut s.j1, &s.lease, &s.irq)
        .unwrap();
    assert!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq::Outcome::Handled, 11)
            .is_err()
    );
}

#[test]
fn handler_becoming_unavailable_during_j2_unregistration_is_rejected() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 10)
        .unwrap();
    s.j2.begin_unregister(&s.binding, &s.lease).unwrap();
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq::Outcome::Handled, 11),
        Err(J3Error::BindingUnavailable)
    );
}

#[test]
fn outcome_requires_an_explicit_dispatch_start_marker() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq::Outcome::Handled, 11),
        Err(J3Error::InvalidState),
    );
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::Admitted));
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 11)
        .unwrap();
    assert_eq!(
        s.coordinator
            .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 12),
        Err(J3Error::InvalidState),
    );
}

#[test]
fn unsupported_irq_outcome_retains_delivery_for_recovery() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 10)
        .unwrap();
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq::Outcome::Spurious, 11),
        Err(J3Error::DispatchRejected),
    );
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::RecoveryRequired));
    assert_eq!(s.coordinator.in_flight(), 1);
}

#[test]
fn recording_irq_outcome_does_not_invoke_the_handler() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 10)
        .unwrap();
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq::Outcome::Handled, 11),
        Ok(DispatchOutcome::Handled),
    );
    assert_eq!(s.irq.handled_count(s.vectors[0]), 0);
    assert_eq!(
        s.coordinator.state(&h),
        Ok(DeliveryState::AwaitingAcknowledgement)
    );
}

#[test]
fn dispatch_invokes_handler_through_existing_irq_table() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    assert_eq!(dispatch(&mut s, &h, 11), DispatchOutcome::Handled);
    assert_eq!(s.irq.handled_count(s.vectors[0]), 1);
    assert_eq!(s.irq.in_flight(s.vectors[0]), 0);
    assert_eq!(
        s.coordinator.state(&h),
        Ok(DeliveryState::AwaitingAcknowledgement)
    );
}

#[test]
fn unhandled_handler_result_remains_acknowledgeable() {
    let mut s = setup(mock::unhandled);
    let h = admit(&mut s, 0, 1, 10);
    assert_eq!(dispatch(&mut s, &h, 11), DispatchOutcome::Unhandled);
    assert_eq!(s.irq.unhandled_count(s.vectors[0]), 1);
    assert_eq!(s.coordinator.acknowledge(&h, owner(), 12), Ok(()));
}

#[test]
fn wrong_owner_acknowledgement_is_rejected_without_mutation() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    let wrong = CompletionOwner::new(901).unwrap();
    assert_eq!(
        s.coordinator.acknowledge(&h, wrong, 12),
        Err(J3Error::WrongOwner)
    );
    assert_eq!(s.coordinator.in_flight(), 1);
    assert_eq!(
        s.coordinator.state(&h),
        Ok(DeliveryState::AwaitingAcknowledgement)
    );
}

#[test]
fn acknowledgement_completes_exactly_once_and_stales_handle() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    s.coordinator.acknowledge(&h, owner(), 12).unwrap();
    assert_eq!(s.coordinator.in_flight(), 0);
    assert_eq!(
        s.coordinator.acknowledge(&h, owner(), 13),
        Err(J3Error::StaleHandle)
    );
    assert!(s.coordinator.audit().is_clean());
}

#[test]
fn deferred_completion_retains_owner_and_completes_once() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    let token = s.coordinator.defer(&h, owner(), 12, 80).unwrap();
    assert_eq!(s.coordinator.queue_len(), 1);
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::Deferred));
    s.coordinator.complete(&token, 13).unwrap();
    assert_eq!(s.coordinator.in_flight(), 0);
    assert_eq!(s.coordinator.queue_len(), 0);
    assert_eq!(
        s.coordinator.complete(&token, 14),
        Err(J3Error::StaleHandle)
    );
}

#[test]
fn deferred_queue_capacity_exhaustion_is_atomic() {
    let s = setup(mock::handled);
    let mut c = DeliveryCoordinator::<8, 1>::new(44, DeliveryPolicy::new(100, 8).unwrap()).unwrap();
    let h0 = c
        .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 1, 60), 10)
        .unwrap();
    let h1 = c
        .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[1], 2, 60), 10)
        .unwrap();
    dispatch_with(&mut c, &s.j2, &s.binding, &s.irq, &h0, 11);
    dispatch_with(&mut c, &s.j2, &s.binding, &s.irq, &h1, 11);
    let _token = c.defer(&h0, owner(), 12, 70).unwrap();
    assert_eq!(c.defer(&h1, owner(), 12, 70), Err(J3Error::QueueFull));
    assert_eq!(c.state(&h1), Ok(DeliveryState::AwaitingAcknowledgement));
    assert_eq!(c.in_flight(), 2);
    assert!(c.audit().is_clean());
}

#[test]
fn cancellation_before_dispatch_releases_one_inflight_slot() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator.cancel(&h, owner(), 11).unwrap();
    assert_eq!(s.coordinator.in_flight(), 0);
    assert_eq!(
        s.coordinator.cancel(&h, owner(), 12),
        Err(J3Error::StaleHandle)
    );
}

#[test]
fn cancellation_during_deferred_state_removes_queue_entry() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    let _token = s.coordinator.defer(&h, owner(), 12, 80).unwrap();
    s.coordinator.cancel(&h, owner(), 13).unwrap();
    assert_eq!(s.coordinator.queue_len(), 0);
    assert_eq!(s.coordinator.in_flight(), 0);
}

#[test]
fn timeout_expiration_retains_delivery_for_recovery() {
    let mut s = setup(mock::handled);
    let h = s
        .coordinator
        .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 1, 20), 10)
        .unwrap();
    assert_eq!(s.coordinator.expire(20), Ok(1));
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::RecoveryRequired));
    assert_eq!(s.coordinator.in_flight(), 1);
    s.coordinator.recover_delivery(&h, owner(), 21, 60).unwrap();
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::Admitted));
    assert!(s.coordinator.audit().is_clean());
}

#[test]
fn deferred_timeout_can_be_recovered_without_losing_queue_ownership() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    let token = s.coordinator.defer(&h, owner(), 12, 20).unwrap();
    assert_eq!(s.coordinator.expire(20), Ok(1));
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::RecoveryRequired));
    s.coordinator.recover_completion(&token, 21, 80).unwrap();
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::Deferred));
    s.coordinator.complete(&token, 22).unwrap();
    assert_eq!(s.coordinator.in_flight(), 0);
}

#[test]
fn stale_generation_cannot_complete_reused_slot() {
    let mut s = setup(mock::handled);
    let old = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &old, 11);
    s.coordinator.acknowledge(&old, owner(), 12).unwrap();
    let new = admit(&mut s, 0, 2, 13);
    assert_ne!(old.id().generation(), new.id().generation());
    assert_eq!(s.coordinator.state(&old), Err(J3Error::StaleHandle));
    assert_eq!(s.coordinator.state(&new), Ok(DeliveryState::Admitted));
}

#[test]
fn in_flight_limit_rejects_without_partial_publication() {
    let s = setup(mock::handled);
    let mut c = DeliveryCoordinator::<8, 4>::new(45, DeliveryPolicy::new(100, 1).unwrap()).unwrap();
    let _first = c
        .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 1, 60), 10)
        .unwrap();
    assert_eq!(
        c.admit(&s.j2, &s.binding, &s.irq, request(s.vectors[1], 2, 60), 10),
        Err(J3Error::Capacity)
    );
    assert_eq!(c.live(), 1);
    assert_eq!(c.in_flight(), 1);
}

#[test]
fn registry_capacity_exhaustion_does_not_publish_a_second_record() {
    let s = setup(mock::handled);
    let mut c = DeliveryCoordinator::<1, 2>::new(47, DeliveryPolicy::new(100, 8).unwrap()).unwrap();
    let _first = c
        .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 1, 60), 10)
        .unwrap();
    assert_eq!(
        c.admit(&s.j2, &s.binding, &s.irq, request(s.vectors[1], 2, 60), 10),
        Err(J3Error::Capacity)
    );
    assert_eq!(c.live(), 1);
    assert_eq!(c.in_flight(), 1);
    assert!(c.audit().is_clean());
}

#[test]
fn invalid_deadline_and_excessive_timeout_are_rejected() {
    let mut s = setup(mock::handled);
    assert_eq!(
        s.coordinator
            .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 1, 10), 10),
        Err(J3Error::InvalidDeadline)
    );
    assert_eq!(
        s.coordinator.admit(
            &s.j2,
            &s.binding,
            &s.irq,
            request(s.vectors[0], 2, 1_000),
            10
        ),
        Err(J3Error::TimeoutTooLong)
    );
}

#[test]
fn clock_regression_is_rejected() {
    let mut s = setup(mock::handled);
    let _h = admit(&mut s, 0, 1, 20);
    assert_eq!(s.coordinator.expire(19), Err(J3Error::ClockRegression));
}

#[test]
fn failed_defer_does_not_change_acknowledgement_state() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    assert_eq!(
        s.coordinator.defer(&h, owner(), 11, 30),
        Err(J3Error::InvalidState)
    );
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::Admitted));
}

#[test]
fn binding_identity_is_checked_again_when_recording_outcome() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 10)
        .unwrap();
    let other = j2::registry::BindingRegistry::<8>::new(23).unwrap();
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &other, &s.binding, &s.irq, irq::Outcome::Handled, 11),
        Err(J3Error::BindingUnavailable)
    );
}

#[test]
fn irq_table_missing_owner_fails_closed() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 10)
        .unwrap();
    let owner = irq::Owner::new(77).unwrap();
    s.irq.deregister(s.vectors[0], owner).unwrap();
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq::Outcome::Handled, 11),
        Err(J3Error::BindingUnavailable)
    );
    assert_eq!(s.coordinator.in_flight(), 1);
}

#[test]
fn audit_detects_inflight_accounting_corruption() {
    let mut s = setup(mock::handled);
    let _h = admit(&mut s, 0, 1, 10);
    s.coordinator.in_flight = 0;
    assert!(!s.coordinator.audit().is_clean());
}

#[test]
fn statistics_report_bounded_inflight_and_high_water() {
    let mut s = setup(mock::handled);
    let _h = admit(&mut s, 0, 1, 10);
    let stats = s.coordinator.statistics();
    assert_eq!(stats.current_in_flight, 1);
    assert_eq!(stats.high_water, 1);
    assert_eq!(stats.admitted, 1);
}

#[test]
fn dispatch_cannot_be_cancelled_as_if_it_never_ran() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    assert_eq!(
        s.coordinator.cancel(&h, owner(), 12),
        Err(J3Error::InvalidState)
    );
}

#[test]
fn expired_delivery_rejects_late_irq_outcome_for_recovery() {
    let mut s = setup(mock::handled);
    let h = s
        .coordinator
        .admit(&s.j2, &s.binding, &s.irq, request(s.vectors[0], 1, 20), 10)
        .unwrap();
    s.coordinator
        .begin_irq_delivery(&h, &s.j2, &s.binding, &s.irq, 19)
        .unwrap();
    let irq_outcome = irq::dispatch(&s.irq, &mut TestSoftwareController, s.vectors[0]);
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq_outcome, 20),
        Err(J3Error::Expired)
    );
    assert_eq!(s.irq.handled_count(s.vectors[0]), 1);
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::RecoveryRequired));
    assert_eq!(s.coordinator.in_flight(), 1);
    assert_eq!(
        s.coordinator.cancel(&h, owner(), 21),
        Err(J3Error::InvalidState)
    );
    s.coordinator.recover_delivery(&h, owner(), 21, 60).unwrap();
    assert_eq!(s.coordinator.state(&h), Ok(DeliveryState::RecoveryRequired));
    assert_eq!(
        s.coordinator
            .record_irq_outcome(&h, &s.j2, &s.binding, &s.irq, irq_outcome, 22),
        Ok(DispatchOutcome::Handled),
    );
    assert_eq!(
        s.coordinator.state(&h),
        Ok(DeliveryState::AwaitingAcknowledgement)
    );
    assert_eq!(
        s.coordinator.cancel(&h, owner(), 23),
        Err(J3Error::InvalidState)
    );
}

#[test]
fn audit_matches_queue_and_inflight_counts_after_defer() {
    let mut s = setup(mock::handled);
    let h = admit(&mut s, 0, 1, 10);
    dispatch(&mut s, &h, 11);
    let _token = s.coordinator.defer(&h, owner(), 12, 80).unwrap();
    let report = s.coordinator.audit();
    assert!(report.is_clean());
    assert_eq!(report.queued_records, 1);
    assert_eq!(report.counted_in_flight, 1);
}
