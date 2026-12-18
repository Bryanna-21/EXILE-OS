use super::irq_adapter::IrqOperations;
use super::*;
use crate::{
    e2::device_id::{BusKind, DeviceId},
    i1::{bar::BarSet, device::DeviceTable},
    irq::{self, HandlerResult, InterruptController, Owner},
    j1::{
        self,
        identity::HolderId,
        request::{DeliveryMode, InterruptRequest},
    },
};
use core::sync::atomic::{AtomicBool, Ordering};

fn dev() -> DeviceId {
    DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap()
}
fn holder() -> HolderId {
    HolderId::new(77).unwrap()
}
fn handler(_: u8, _: usize) -> HandlerResult {
    HandlerResult::Handled
}
static BLOCK_HANDLER: AtomicBool = AtomicBool::new(false);
static HANDLER_ENTERED: AtomicBool = AtomicBool::new(false);
fn blocking_handler(_: u8, _: usize) -> HandlerResult {
    HANDLER_ENTERED.store(true, Ordering::Release);
    while !BLOCK_HANDLER.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
    HandlerResult::Handled
}
#[derive(Default)]
struct TestController;
impl InterruptController for TestController {
    fn name(&self) -> &'static str {
        "J2 test controller"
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
fn setup() -> (
    j1::registry::InterruptRegistry<8, 16>,
    DeviceTable<4>,
    irq::IrqTable,
    registry::BindingRegistry<8>,
    j1::handle::InterruptHandle,
) {
    let d = dev();
    let mut devices = DeviceTable::<4>::new();
    devices.register(d, BarSet::new()).unwrap();
    let mut j = j1::registry::InterruptRegistry::new(21).unwrap();
    let lease = j
        .reserve(
            InterruptRequest {
                device: d,
                holder: holder(),
                mode: DeliveryMode::Msix,
                vectors: 2,
            },
            &devices,
        )
        .unwrap();
    (
        j,
        devices,
        irq::IrqTable::new(),
        registry::BindingRegistry::new(22).unwrap(),
        lease,
    )
}
fn request(h: irq::Handler) -> request::BindRequest {
    request::BindRequest {
        handler: h,
        cookie: 9,
    }
}

#[test]
fn binds_all_vectors_through_real_irq_table() {
    let (mut j, d, irq, mut r, l) = setup();
    let h = r.bind(&mut j, &l, &d, &irq, request(handler)).unwrap();
    assert_eq!(r.state(&h), Ok(lifecycle::BindingState::Bound));
    assert_eq!(r.vectors(&h).unwrap().len(), 2);
    assert!(r.audit(&irq).is_clean());
    assert_eq!(
        j.claim_handler_binding(&l, &d).unwrap_err(),
        j1::error::J1Error::HandlerBound
    );
}

#[test]
fn j1_release_is_blocked_until_all_handlers_are_removed() {
    let (mut j, d, irq, mut r, l) = setup();
    let h = r.bind(&mut j, &l, &d, &irq, request(handler)).unwrap();
    assert_eq!(
        j.begin_release(&l, holder()),
        Err(j1::error::J1Error::HandlerBound)
    );
    r.unregister(&h, &mut j, &l, &irq).unwrap();
    assert!(j.begin_release(&l, holder()).is_ok());
}

#[test]
fn begin_unregistration_does_not_claim_the_handler_is_already_removed() {
    let (mut j, d, irq_table, mut r, l) = setup();
    let h = r
        .bind(&mut j, &l, &d, &irq_table, request(handler))
        .unwrap();
    let vector = r.vectors(&h).unwrap().get(0).unwrap().vector;
    r.begin_unregister(&h, &l).unwrap();
    assert_eq!(
        r.state(&h),
        Ok(lifecycle::BindingState::UnregistrationPending)
    );
    assert_eq!(
        irq_table.owner_of(vector),
        Some(Owner::new(holder().get()).unwrap())
    );
    assert_eq!(
        j.begin_release(&l, holder()),
        Err(j1::error::J1Error::HandlerBound)
    );
    r.complete_unregister(&h, &mut j, &l, &irq_table).unwrap();
    assert_eq!(irq_table.owner_of(vector), None);
}

#[test]
fn successful_unregistration_retires_generation_and_stales_handle() {
    let (mut j, d, irq, mut r, l) = setup();
    let h = r.bind(&mut j, &l, &d, &irq, request(handler)).unwrap();
    r.unregister(&h, &mut j, &l, &irq).unwrap();
    assert_eq!(r.state(&h), Err(error::J2Error::StaleHandle));
    assert_eq!(
        r.recover(&h, &mut j, &l, &irq),
        Err(error::J2Error::StaleHandle)
    );
}

#[test]
fn foreign_registry_rejects_binding_capability() {
    let (mut j, d, irq, mut r, l) = setup();
    let h = r.bind(&mut j, &l, &d, &irq, request(handler)).unwrap();
    let other = registry::BindingRegistry::<4>::new(23).unwrap();
    assert_eq!(other.state(&h), Err(error::J2Error::ForeignHandle));
}

#[test]
fn second_binding_for_same_j1_lease_is_rejected() {
    let (mut j, d, irq, mut r, l) = setup();
    let _first = r.bind(&mut j, &l, &d, &irq, request(handler)).unwrap();
    assert_eq!(
        r.bind(&mut j, &l, &d, &irq, request(handler)),
        Err(error::J2Error::J1(j1::error::J1Error::HandlerBound))
    );
}

#[test]
fn capacity_exhaustion_does_not_claim_the_j1_lease() {
    let (mut j, d, irq, _r, l) = setup();
    let mut zero = registry::BindingRegistry::<0>::new(24).unwrap();
    assert_eq!(
        zero.bind(&mut j, &l, &d, &irq, request(handler)),
        Err(error::J2Error::Capacity)
    );
    assert!(j.begin_release(&l, holder()).is_ok());
}

#[test]
fn wrong_j1_lease_cannot_unregister_a_binding() {
    let (mut j, d, irq, mut r, l) = setup();
    let h = r.bind(&mut j, &l, &d, &irq, request(handler)).unwrap();
    let other = j
        .reserve(
            InterruptRequest {
                device: dev(),
                holder: holder(),
                mode: DeliveryMode::Msix,
                vectors: 1,
            },
            &d,
        )
        .unwrap();
    assert_eq!(
        r.unregister(&h, &mut j, &other, &irq),
        Err(error::J2Error::WrongLease)
    );
    r.unregister(&h, &mut j, &l, &irq).unwrap();
}

#[test]
fn foreign_j1_registry_handle_is_rejected_before_irq_cleanup() {
    let (mut j, d, irq_table, mut r, l) = setup();
    let h = r
        .bind(&mut j, &l, &d, &irq_table, request(handler))
        .unwrap();
    let mut foreign_registry = j1::registry::InterruptRegistry::<8, 16>::new(99).unwrap();
    let foreign_lease = foreign_registry
        .reserve(
            InterruptRequest {
                device: dev(),
                holder: holder(),
                mode: DeliveryMode::Msix,
                vectors: 1,
            },
            &d,
        )
        .unwrap();
    assert_eq!(
        r.unregister(&h, &mut j, &foreign_lease, &irq_table),
        Err(error::J2Error::WrongLease)
    );
    assert_eq!(r.state(&h), Ok(lifecycle::BindingState::Bound));
    r.unregister(&h, &mut j, &l, &irq_table).unwrap();
}

#[test]
fn partial_multi_vector_registration_rolls_back_before_returning_error() {
    let (mut j, d, irq, mut r, l) = setup();
    let conflict = Owner::new(900).unwrap();
    irq.register(0x31, conflict, handler, 0).unwrap();
    assert_eq!(
        r.bind(&mut j, &l, &d, &irq, request(handler)),
        Err(error::J2Error::RegistrationFailed(irq::IrqError::InUse))
    );
    assert_eq!(irq.owner_of(0x30), None, "first vector must be rolled back");
    assert_eq!(
        irq.owner_of(0x31),
        Some(conflict),
        "foreign registration must remain untouched"
    );
    assert!(
        j.begin_release(&l, holder()).is_ok(),
        "J1 obligation must be cleared after complete rollback"
    );
}

#[test]
fn partial_registration_rollback_failure_is_retained_and_recoverable() {
    let (mut j, d, _irq_table, mut r, l) = setup();
    let mock = mock::MockIrq::new();
    mock.fail_registration_on(0x31);
    mock.fail_deregistration_once_on(0x30);
    let h = r.bind(&mut j, &l, &d, &mock, request(handler)).unwrap();
    assert_eq!(r.state(&h), Ok(lifecycle::BindingState::RecoveryRequired));
    assert_eq!(
        r.last_error(&h).unwrap(),
        Some(error::J2Error::UnregistrationPending(irq::IrqError::Busy))
    );
    assert_eq!(
        r.primary_error(&h).unwrap(),
        Some(error::J2Error::RegistrationFailed(irq::IrqError::InUse))
    );
    assert_eq!(
        mock.owner_of(0x30),
        Some(Owner::new(holder().get()).unwrap())
    );
    assert!(r.audit(&mock).is_clean());
    assert_eq!(
        j.begin_release(&l, holder()),
        Err(j1::error::J1Error::HandlerBound)
    );
    r.recover(&h, &mut j, &l, &mock).unwrap();
    assert_eq!(mock.owner_of(0x30), None);
    assert!(j.begin_release(&l, holder()).is_ok());
}

#[test]
fn audit_detects_missing_irq_owner_and_recovery_is_idempotent() {
    let (mut j, d, _irq_table, mut r, l) = setup();
    let mock = mock::MockIrq::new();
    let h = r.bind(&mut j, &l, &d, &mock, request(handler)).unwrap();
    let vector = r.vectors(&h).unwrap().get(0).unwrap().vector;
    r.begin_unregister(&h, &l).unwrap();
    mock.deregister(vector, Owner::new(holder().get()).unwrap())
        .unwrap();
    let report = r.audit(&mock);
    assert_eq!(report.missing_owners, 1);
    assert!(!report.is_clean());
    r.recover(&h, &mut j, &l, &mock).unwrap();
    assert!(r.audit(&mock).is_clean());
    assert!(j.begin_release(&l, holder()).is_ok());
}

#[test]
fn registration_failure_on_first_vector_leaves_no_j2_obligation() {
    let (mut j, d, irq, mut r, l) = setup();
    let conflict = Owner::new(901).unwrap();
    irq.register(0x30, conflict, handler, 0).unwrap();
    assert_eq!(
        r.bind(&mut j, &l, &d, &irq, request(handler)),
        Err(error::J2Error::RegistrationFailed(irq::IrqError::InUse))
    );
    assert!(j.begin_release(&l, holder()).is_ok());
}

#[test]
fn busy_unregistration_retains_owner_and_j1_obligation_then_recovers() {
    let (mut j, d, irq_table, mut r, l) = setup();
    BLOCK_HANDLER.store(false, Ordering::Release);
    HANDLER_ENTERED.store(false, Ordering::Release);
    let h = r
        .bind(&mut j, &l, &d, &irq_table, request(blocking_handler))
        .unwrap();
    let vector = r.vectors(&h).unwrap().get(0).unwrap().vector;
    std::thread::scope(|scope| {
        let table = &irq_table;
        let dispatch = scope.spawn(move || {
            let mut controller = TestController;
            irq::dispatch(table, &mut controller, vector)
        });
        while !HANDLER_ENTERED.load(Ordering::Acquire) {
            core::hint::spin_loop();
        }
        let failure = r.unregister(&h, &mut j, &l, &irq_table).unwrap_err();
        assert_eq!(
            failure,
            error::J2Error::UnregistrationPending(irq::IrqError::Busy)
        );
        assert_eq!(r.state(&h), Ok(lifecycle::BindingState::RecoveryRequired));
        assert!(r.last_error(&h).unwrap().is_some());
        assert_eq!(
            j.begin_release(&l, holder()),
            Err(j1::error::J1Error::HandlerBound)
        );
        let mut controller = TestController;
        assert_eq!(
            irq::dispatch(&irq_table, &mut controller, vector),
            irq::Outcome::Unhandled,
            "closed admission must not re-enter the unpublished handler"
        );
        BLOCK_HANDLER.store(true, Ordering::Release);
        assert_eq!(dispatch.join().unwrap(), irq::Outcome::Handled);
    });
    r.recover(&h, &mut j, &l, &irq_table).unwrap();
    assert_eq!(irq_table.owner_of(vector), None);
    assert!(j.begin_release(&l, holder()).is_ok());
    assert!(r.audit(&irq_table).is_clean());
}

#[test]
fn generation_never_wraps_and_retires_slot() {
    let mut g = generation::SlotGeneration {
        current: u32::MAX,
        retired: false,
    };
    assert!(!g.advance());
    assert!(g.retired());
}

#[test]
fn statistics_saturate() {
    let mut n = u64::MAX;
    statistics::bump(&mut n);
    assert_eq!(n, u64::MAX);
}

#[test]
fn reserved_vectors_are_rejected() {
    let mut v = types::VectorList::empty();
    assert!(v.push(crate::g3::interrupt::VectorLease {
        vector: 0xf0,
        owner: holder().get(),
        generation: 1
    }));
    assert_eq!(
        policy::validate_vectors(&v, holder()),
        Err(error::J2Error::InvalidVector)
    );
}

#[test]
fn exception_vectors_are_rejected() {
    let mut v = types::VectorList::empty();
    assert!(v.push(crate::g3::interrupt::VectorLease {
        vector: 0x1f,
        owner: holder().get(),
        generation: 1
    }));
    assert_eq!(
        policy::validate_vectors(&v, holder()),
        Err(error::J2Error::InvalidVector)
    );
}

#[test]
fn foreign_or_generationless_g3_vector_lease_is_rejected() {
    let mut foreign = types::VectorList::empty();
    foreign.push(crate::g3::interrupt::VectorLease {
        vector: 0x41,
        owner: holder().get() + 1,
        generation: 1,
    });
    assert_eq!(
        policy::validate_vectors(&foreign, holder()),
        Err(error::J2Error::InvalidLease)
    );
    let mut stale = types::VectorList::empty();
    stale.push(crate::g3::interrupt::VectorLease {
        vector: 0x42,
        owner: holder().get(),
        generation: 0,
    });
    assert_eq!(
        policy::validate_vectors(&stale, holder()),
        Err(error::J2Error::InvalidLease)
    );
}

#[test]
fn duplicate_vectors_are_rejected() {
    let mut v = types::VectorList::empty();
    v.push(crate::g3::interrupt::VectorLease {
        vector: 0x40,
        owner: holder().get(),
        generation: 1,
    });
    v.push(crate::g3::interrupt::VectorLease {
        vector: 0x40,
        owner: holder().get(),
        generation: 2,
    });
    assert_eq!(
        policy::validate_vectors(&v, holder()),
        Err(error::J2Error::DuplicateVector)
    );
}

#[test]
fn invalid_registry_tag_is_rejected() {
    assert!(matches!(
        registry::BindingRegistry::<2>::new(0),
        Err(error::J2Error::InvalidRegistryTag)
    ));
}

#[test]
fn dispatch_adapter_keeps_existing_dispatch_authoritative() {
    assert!(USE_EXISTING_IRQ_DISPATCH);
}
