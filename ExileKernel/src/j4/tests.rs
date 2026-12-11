use super::{
    capabilities::Capabilities,
    controller::ControllerDescriptor,
    controller_kind::ControllerKind,
    destination::Destination,
    errors::J4Error,
    hardware::{self, HardwareOperation, HardwareStatus},
    identity::{ControllerId, SourceId},
    polarity::Polarity,
    registry::InterruptFabric,
    route::RouteState,
    routing_policy::RoutingPolicy,
    source::SourceDescriptor,
    source_kind::SourceKind,
    trigger::Trigger,
};
fn caps() -> Capabilities {
    Capabilities::new(3, 3, 8, true, true).unwrap()
}
fn setup() -> (
    InterruptFabric<4, 4, 4, 4>,
    super::controller_registry::ControllerHandle,
    super::source_registry::SourceHandle,
) {
    let mut f = InterruptFabric::new(77, RoutingPolicy::conservative()).unwrap();
    let c = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(1),
            kind: ControllerKind::IoApic,
            capabilities: caps(),
            owner: 9,
        })
        .unwrap();
    let s = f
        .register_source(SourceDescriptor {
            id: SourceId(2),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 9,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    (f, c, s)
}
#[test]
fn controller_registration_publishes_one_record() {
    let (f, _, _) = setup();
    assert_eq!(f.statistics().controllers_live, 1);
    assert!(f.audit().is_clean());
}
#[test]
fn duplicate_controller_identity_is_rejected() {
    let (mut f, _, _) = setup();
    assert_eq!(
        f.register_controller(ControllerDescriptor {
            id: ControllerId(1),
            kind: ControllerKind::IoApic,
            capabilities: caps(),
            owner: 9
        })
        .err(),
        Some(J4Error::DuplicateIdentity)
    );
}
#[test]
fn zero_controller_identity_is_rejected() {
    let (mut f, _, _) = setup();
    assert_eq!(
        f.register_controller(ControllerDescriptor {
            id: ControllerId(0),
            kind: ControllerKind::Software,
            capabilities: caps(),
            owner: 9
        })
        .err(),
        Some(J4Error::InvalidIdentity)
    );
}
#[test]
fn zero_controller_owner_is_rejected() {
    let (mut f, _, _) = setup();
    assert_eq!(
        f.register_controller(ControllerDescriptor {
            id: ControllerId(9),
            kind: ControllerKind::Software,
            capabilities: caps(),
            owner: 0
        })
        .err(),
        Some(J4Error::InvalidIdentity)
    );
}
#[test]
fn controller_retirement_checks_owner() {
    let (mut f, c, _) = setup();
    assert_eq!(f.retire_controller(&c, 8), Err(J4Error::WrongOwner));
    f.retire_controller(&c, 9).unwrap();
}
#[test]
fn source_retirement_checks_owner() {
    let (mut f, _, s) = setup();
    assert_eq!(f.retire_source(&s, 8), Err(J4Error::WrongOwner));
    f.retire_source(&s, 9).unwrap();
}
#[test]
fn foreign_controller_handle_is_rejected() {
    let (_, c, s) = setup();
    let mut other = InterruptFabric::<4, 4, 4, 4>::new(78, RoutingPolicy::conservative()).unwrap();
    assert_eq!(
        other.prepare_route(&c, &s, 9, Destination::Cpu(0)).err(),
        Some(J4Error::ForeignHandle)
    );
}
#[test]
fn controller_retirement_is_blocked_by_route() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    assert_eq!(f.retire_controller(&c, 9), Err(J4Error::InUse));
    f.retire_route(&r, 9).unwrap();
    f.retire_controller(&c, 9).unwrap();
}
#[test]
fn controller_handle_stales_after_retirement() {
    let (mut f, c, _) = setup();
    f.retire_controller(&c, 9).unwrap();
    assert_eq!(f.retire_controller(&c, 9), Err(J4Error::StaleHandle));
}
#[test]
fn controller_capacity_is_bounded() {
    let mut f = InterruptFabric::<1, 2, 2, 2>::new(1, RoutingPolicy::conservative()).unwrap();
    f.register_controller(ControllerDescriptor {
        id: ControllerId(1),
        kind: ControllerKind::Software,
        capabilities: caps(),
        owner: 9,
    })
    .unwrap();
    assert_eq!(
        f.register_controller(ControllerDescriptor {
            id: ControllerId(2),
            kind: ControllerKind::Software,
            capabilities: caps(),
            owner: 9
        })
        .err(),
        Some(J4Error::Capacity)
    );
}
#[test]
fn source_registration_publishes_one_record() {
    let (f, _, _) = setup();
    assert_eq!(f.statistics().sources_live, 1);
}
#[test]
fn duplicate_source_identity_is_rejected() {
    let (mut f, _, _) = setup();
    assert_eq!(
        f.register_source(SourceDescriptor {
            id: SourceId(2),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 9,
            preferred: Destination::Cpu(0)
        })
        .err(),
        Some(J4Error::DuplicateIdentity)
    );
}
#[test]
fn reserved_source_is_rejected() {
    let (mut f, _, _) = setup();
    assert_eq!(
        f.register_source(SourceDescriptor {
            id: SourceId(3),
            kind: SourceKind::Reserved,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 9,
            preferred: Destination::Cpu(0)
        })
        .err(),
        Some(J4Error::ReservedSource)
    );
}
#[test]
fn zero_source_owner_is_rejected() {
    let (mut f, _, _) = setup();
    assert_eq!(
        f.register_source(SourceDescriptor {
            id: SourceId(3),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 0,
            preferred: Destination::Cpu(0)
        })
        .err(),
        Some(J4Error::InvalidIdentity)
    );
}
#[test]
fn source_retirement_is_blocked_by_route() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    assert_eq!(f.retire_source(&s, 9), Err(J4Error::InUse));
    f.retire_route(&r, 9).unwrap();
    f.retire_source(&s, 9).unwrap();
}
#[test]
fn source_handle_stales_after_retirement() {
    let (mut f, _, s) = setup();
    f.retire_source(&s, 9).unwrap();
    assert_eq!(f.retire_source(&s, 9), Err(J4Error::StaleHandle));
}
#[test]
fn trigger_capability_mismatch_is_rejected() {
    let (mut f, c, s) = setup();
    let c2 = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(8),
            kind: ControllerKind::IoApic,
            capabilities: Capabilities::new(2, 3, 2, true, false).unwrap(),
            owner: 9,
        })
        .unwrap();
    assert_eq!(
        f.prepare_route(&c2, &s, 9, Destination::Cpu(0)).err(),
        Some(J4Error::CapabilityMismatch)
    );
    let _ = (&mut f, &c);
}
#[test]
fn polarity_capability_mismatch_is_rejected() {
    let (mut f, c, _) = setup();
    let s = f
        .register_source(SourceDescriptor {
            id: SourceId(4),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveLow,
            owner: 9,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let c2 = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(8),
            kind: ControllerKind::IoApic,
            capabilities: Capabilities::new(3, 1, 2, true, false).unwrap(),
            owner: 9,
        })
        .unwrap();
    assert_eq!(
        f.prepare_route(&c2, &s, 9, Destination::Cpu(0)).err(),
        Some(J4Error::CapabilityMismatch)
    );
    let _ = &c;
}
#[test]
fn broadcast_destination_requires_capability() {
    let (mut f, c, s) = setup();
    let c2 = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(8),
            kind: ControllerKind::IoApic,
            capabilities: Capabilities::new(3, 3, 1, true, false).unwrap(),
            owner: 9,
        })
        .unwrap();
    assert_eq!(
        f.prepare_route(&c2, &s, 9, Destination::AnyCpu).err(),
        Some(J4Error::DestinationRejected)
    );
    let _ = &c;
}
#[test]
fn msi_source_is_denied_by_conservative_policy() {
    let (mut f, c, _) = setup();
    let s = f
        .register_source(SourceDescriptor {
            id: SourceId(5),
            kind: SourceKind::PciMsi,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 9,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let m = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(9),
            kind: ControllerKind::LocalApic,
            capabilities: caps(),
            owner: 9,
        })
        .unwrap();
    assert_eq!(
        f.prepare_route(&m, &s, 9, Destination::Cpu(0)).err(),
        Some(J4Error::PolicyDenied)
    );
    let _ = &c;
}
#[test]
fn incompatible_source_controller_pair_is_denied() {
    let (mut f, _, s) = setup();
    let pic = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(9),
            kind: ControllerKind::Pic8259,
            capabilities: caps(),
            owner: 9,
        })
        .unwrap();
    let msi = f
        .register_source(SourceDescriptor {
            id: SourceId(6),
            kind: SourceKind::PciMsi,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 9,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    assert_eq!(
        f.prepare_route(&pic, &msi, 9, Destination::Cpu(0)).err(),
        Some(J4Error::PolicyDenied)
    );
    let _ = &s;
}
#[test]
fn route_prepare_is_reserved_not_active() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    assert_eq!(f.statistics().routes_live, 0);
    assert_eq!(f.audit().reserved_routes, 1);
    assert_eq!(f.commit(&t).unwrap().key().generation(), 1);
}
#[test]
fn route_commit_publishes_once() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    assert_eq!(f.route_state(&r), Ok(RouteState::Active));
    assert_eq!(f.statistics().routes_live, 1);
    assert!(f.audit().is_clean());
}
#[test]
fn route_abort_releases_reservation() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    f.abort(&t).unwrap();
    assert_eq!(f.statistics().routes_live, 0);
    assert_eq!(f.audit().transactions, 0);
}
#[test]
fn double_abort_is_rejected() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    f.abort(&t).unwrap();
    assert_eq!(f.abort(&t), Err(J4Error::StaleHandle));
}
#[test]
fn one_source_cannot_be_routed_twice() {
    let (mut f, c, s) = setup();
    let _t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    assert_eq!(
        f.prepare_route(&c, &s, 9, Destination::Cpu(1)).err(),
        Some(J4Error::RouteConflict)
    );
}
#[test]
fn active_route_prevents_conflicting_second_route() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let _r = f.commit(&t).unwrap();
    assert_eq!(
        f.prepare_route(&c, &s, 9, Destination::Cpu(0)).err(),
        Some(J4Error::RouteConflict)
    );
}
#[test]
fn wrong_route_owner_cannot_retire() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    assert_eq!(f.retire_route(&r, 10), Err(J4Error::WrongOwner));
}
#[test]
fn route_retirement_is_exactly_once() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    f.retire_route(&r, 9).unwrap();
    assert_eq!(f.retire_route(&r, 9), Err(J4Error::StaleHandle));
}
#[test]
fn stale_route_handle_is_rejected() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    f.retire_route(&r, 9).unwrap();
    assert_eq!(f.route_state(&r), Err(J4Error::StaleHandle));
}
#[test]
fn foreign_route_handle_is_rejected() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    let g = InterruptFabric::<4, 4, 4, 4>::new(78, RoutingPolicy::conservative()).unwrap();
    assert_eq!(g.route_state(&r), Err(J4Error::ForeignHandle));
}
#[test]
fn route_slot_generation_changes_after_reuse() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    let old = r.key().generation();
    f.retire_route(&r, 9).unwrap();
    let s2 = f
        .register_source(SourceDescriptor {
            id: SourceId(10),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 9,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let t2 = f.prepare_route(&c, &s2, 9, Destination::Cpu(0)).unwrap();
    let r2 = f.commit(&t2).unwrap();
    assert_ne!(old, r2.key().generation());
}
#[test]
fn transaction_capacity_is_bounded() {
    let mut small = InterruptFabric::<2, 2, 2, 1>::new(3, RoutingPolicy::conservative()).unwrap();
    let cc = small
        .register_controller(ControllerDescriptor {
            id: ControllerId(1),
            kind: ControllerKind::IoApic,
            capabilities: caps(),
            owner: 1,
        })
        .unwrap();
    let ss = small
        .register_source(SourceDescriptor {
            id: SourceId(1),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 1,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let ss2 = small
        .register_source(SourceDescriptor {
            id: SourceId(2),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 1,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let _ = small
        .prepare_route(&cc, &ss, 1, Destination::Cpu(0))
        .unwrap();
    assert_eq!(
        small.prepare_route(&cc, &ss2, 1, Destination::Cpu(0)).err(),
        Some(J4Error::Capacity)
    );
}
#[test]
fn route_capacity_is_bounded() {
    let mut f = InterruptFabric::<2, 2, 1, 2>::new(4, RoutingPolicy::conservative()).unwrap();
    let c = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(1),
            kind: ControllerKind::IoApic,
            capabilities: caps(),
            owner: 1,
        })
        .unwrap();
    let s = f
        .register_source(SourceDescriptor {
            id: SourceId(1),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 1,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let s2 = f
        .register_source(SourceDescriptor {
            id: SourceId(2),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 1,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    let _t = f.prepare_route(&c, &s, 1, Destination::Cpu(0)).unwrap();
    assert_eq!(
        f.prepare_route(&c, &s2, 1, Destination::Cpu(0)).err(),
        Some(J4Error::Capacity)
    );
}
#[test]
fn policy_route_limit_is_enforced() {
    let mut p = RoutingPolicy::conservative();
    p.max_live_routes = 0;
    let mut f = InterruptFabric::<2, 2, 2, 2>::new(5, p).unwrap();
    let c = f
        .register_controller(ControllerDescriptor {
            id: ControllerId(1),
            kind: ControllerKind::IoApic,
            capabilities: caps(),
            owner: 1,
        })
        .unwrap();
    let s = f
        .register_source(SourceDescriptor {
            id: SourceId(1),
            kind: SourceKind::Platform,
            trigger: Trigger::Edge,
            polarity: Polarity::ActiveHigh,
            owner: 1,
            preferred: Destination::Cpu(0),
        })
        .unwrap();
    assert_eq!(
        f.prepare_route(&c, &s, 1, Destination::Cpu(0)).err(),
        Some(J4Error::Capacity)
    );
}
#[test]
fn audit_is_clean_after_prepare() {
    let (mut f, c, s) = setup();
    let _t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    assert!(f.audit().is_clean());
}
#[test]
fn audit_is_clean_after_abort() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    f.abort(&t).unwrap();
    assert!(f.audit().is_clean());
}
#[test]
fn audit_is_clean_after_commit_and_retire() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    f.retire_route(&r, 9).unwrap();
    assert!(f.audit().is_clean());
}
#[test]
fn statistics_track_high_water() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    assert_eq!(f.statistics().route_high_water, 1);
    f.retire_route(&r, 9).unwrap();
    assert_eq!(f.statistics().route_high_water, 1);
}
#[test]
fn zero_transaction_owner_is_rejected() {
    let (mut f, c, s) = setup();
    assert_eq!(
        f.prepare_route(&c, &s, 0, Destination::Cpu(0)).err(),
        Some(J4Error::InvalidIdentity)
    );
}
#[test]
fn foreign_transaction_handle_is_rejected() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let mut g = InterruptFabric::<4, 4, 4, 4>::new(78, RoutingPolicy::conservative()).unwrap();
    assert_eq!(g.abort(&t), Err(J4Error::ForeignHandle));
}
#[test]
fn stale_transaction_after_commit_is_rejected() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let _r = f.commit(&t).unwrap();
    assert_eq!(f.abort(&t), Err(J4Error::StaleHandle));
}
#[test]
fn source_owner_is_preserved_in_route() {
    let (mut f, c, s) = setup();
    assert_eq!(
        f.prepare_route(&c, &s, 55, Destination::Cpu(0)).err(),
        Some(J4Error::WrongOwner)
    );
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    let r = f.commit(&t).unwrap();
    assert_eq!(f.retire_route(&r, 55), Err(J4Error::WrongOwner));
    assert_eq!(f.retire_route(&r, 9), Ok(()));
}
#[test]
fn hardware_operations_are_explicitly_unsupported() {
    assert_eq!(
        hardware::perform(HardwareOperation::ProgramRoute),
        HardwareStatus::Unsupported
    );
    assert_eq!(
        hardware::perform(HardwareOperation::Acknowledge),
        HardwareStatus::Unsupported
    );
}
#[test]
fn controller_kind_does_not_activate_hardware() {
    let (f, _, _) = setup();
    assert_eq!(f.statistics().controllers_live, 1);
    assert!(!super::HARDWARE_OPERATIONS_SUPPORTED);
}
#[test]
fn route_transaction_does_not_publish_until_commit() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    assert_eq!(f.statistics().routes_live, 0);
    assert_eq!(f.audit().reserved_routes, 1);
    f.commit(&t).unwrap();
    assert_eq!(f.statistics().routes_live, 1);
}
#[test]
fn generation_overflow_retires_slot_without_wrapping() {
    let mut slot = super::generation::Slot {
        generation: super::generation::Generation::from_raw(u32::MAX).unwrap(),
        retired: false,
    };
    slot.retire();
    assert!(slot.retired);
    assert_eq!(slot.generation.get(), u32::MAX);
}
#[test]
fn checked_accounting_rejects_counter_overflow() {
    let mut maximum = u64::MAX;
    assert_eq!(super::accounting::bump(&mut maximum), Err(()));
}
#[test]
fn audit_marks_inconsistent_records() {
    let mut report = super::audit::AuditReport::default();
    super::audit::mark(&mut report, false);
    assert!(!report.is_clean());
    assert_eq!(report.errors, 1);
}
#[test]
fn capabilities_reject_unknown_mask_bits() {
    assert!(Capabilities::new(4, 1, 1, true, false).is_none());
    assert!(Capabilities::new(1, 8, 1, true, false).is_none());
}
#[test]
fn recovery_required_transaction_aborts_explicitly() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    f.require_recovery(&t).unwrap();
    assert_eq!(f.audit().recovery_routes, 1);
    f.abort(&t).unwrap();
    assert!(f.audit().is_clean());
}
#[test]
fn recovery_required_transaction_cannot_commit() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    f.require_recovery(&t).unwrap();
    assert_eq!(f.commit(&t), Err(J4Error::InvalidState));
}
#[test]
fn recovery_required_route_blocks_duplicate_reservation() {
    let (mut f, c, s) = setup();
    let t = f.prepare_route(&c, &s, 9, Destination::Cpu(0)).unwrap();
    f.require_recovery(&t).unwrap();
    assert_eq!(
        f.prepare_route(&c, &s, 9, Destination::Cpu(0)).err(),
        Some(J4Error::RouteConflict)
    );
    f.abort(&t).unwrap();
}
#[test]
fn failed_prepare_is_accounted_and_diagnosed() {
    let (mut f, c, s) = setup();
    assert_eq!(
        f.prepare_route(&c, &s, 0, Destination::Cpu(0)).err(),
        Some(J4Error::InvalidIdentity)
    );
    assert_eq!(f.accounting().failures, 1);
    assert_eq!(f.diagnostics().len(), 1);
    assert_eq!(
        f.diagnostics().get(0).unwrap().reason,
        J4Error::InvalidIdentity
    );
}
#[test]
fn diagnostic_ring_retains_only_bounded_recent_records() {
    let mut ring = super::diagnostics::DiagnosticRing::<2>::new();
    ring.push(J4Error::Capacity).unwrap();
    ring.push(J4Error::WrongOwner).unwrap();
    ring.push(J4Error::InvalidState).unwrap();
    assert_eq!(ring.len(), 2);
    assert_eq!(ring.get(0).unwrap().sequence, 2);
    assert_eq!(ring.get(1).unwrap().sequence, 3);
}
#[test]
fn ownership_token_rejects_foreign_registry_and_wrong_owner() {
    let token = super::ownership::Ownership {
        registry_tag: 1,
        key: super::identity::Key::new(2, 3),
        owner: 4,
    };
    assert_eq!(
        token.validate(9, super::identity::Key::new(2, 3), 4),
        Err(J4Error::ForeignHandle)
    );
    assert_eq!(
        token.validate(1, super::identity::Key::new(2, 3), 5),
        Err(J4Error::WrongOwner)
    );
    assert_eq!(
        token.validate(1, super::identity::Key::new(2, 4), 4),
        Err(J4Error::StaleHandle)
    );
}
