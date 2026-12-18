use super::gate::{AuthorizationBackend, IntegrationCoordinator};
use crate::guardian_b::{
    context::AccessContext,
    decision::Decision,
    ids::{OperationId, ResourceId, SubjectId},
    operation::{Kind, Operation},
    resource::{Class, Resource},
    subject::Subject,
};
use crate::guardian_f::{
    admin::{AdminPrincipal, AdminRights},
    event::Subsystem,
    integration::{EnforcementPoint, SecurityRequest},
    lockdown::RecoveryOperation,
    status::SecurityState,
};

struct FakeBackend {
    active: bool,
    allow: bool,
    version: u64,
    locked: bool,
}

impl FakeBackend {
    const fn active(allow: bool) -> Self {
        Self {
            active: true,
            allow,
            version: 7,
            locked: false,
        }
    }
}

impl AuthorizationBackend for FakeBackend {
    fn is_active(&self) -> bool {
        self.active && !self.locked
    }

    fn authorize(&mut self, _: &AccessContext) -> Decision {
        if self.allow {
            Decision::Allow(1)
        } else {
            Decision::Deny(crate::guardian_b::decision::DenialReason::NoRule)
        }
    }

    fn policy_version(&self) -> u64 {
        self.version
    }

    fn lockdown(&mut self) {
        self.locked = true;
    }
}

fn context() -> AccessContext {
    AccessContext::new(
        Subject::new(SubjectId::new(7).unwrap(), 2, 1),
        Resource::new(ResourceId::new(9).unwrap(), Class::Device, 1),
        Operation::new(OperationId::new(3).unwrap(), Kind::Read),
        1,
    )
}

fn request() -> SecurityRequest {
    SecurityRequest {
        point: EnforcementPoint::DeviceAccess,
        subsystem: Subsystem::Device,
        subject: 7,
        object: 9,
        operation: 3,
    }
}

#[test]
fn activation_requires_active_policy_backend() {
    let mut gate = IntegrationCoordinator::new();
    let dormant = FakeBackend {
        active: false,
        allow: true,
        version: 1,
        locked: false,
    };
    assert_eq!(gate.activate(&dormant, 1), Err(super::Error::Inactive));
    assert_eq!(gate.status().state, SecurityState::Uninitialized);
    let active = FakeBackend::active(true);
    assert!(gate.activate(&active, 2).is_ok());
    assert_eq!(gate.status().state, SecurityState::Active);
}

#[test]
fn allow_records_evidence_before_operation() {
    let mut gate = IntegrationCoordinator::new();
    let mut backend = FakeBackend::active(true);
    assert!(gate.activate(&backend, 1).is_ok());
    let mut ran = false;
    let (value, receipt) = gate
        .mediate(&mut backend, request(), &context(), 2, || {
            ran = true;
            42
        })
        .unwrap();
    assert!(ran);
    assert_eq!(value, 42);
    assert_eq!(receipt.policy_version, 7);
    assert_eq!(
        gate.pop_log().unwrap().event.kind,
        crate::guardian_f::event::EventKind::Authorized
    );
}

#[test]
fn denied_operation_never_runs() {
    let mut gate = IntegrationCoordinator::new();
    let mut backend = FakeBackend::active(false);
    assert!(gate.activate(&backend, 1).is_ok());
    let mut ran = false;
    let result = gate.mediate(&mut backend, request(), &context(), 2, || {
        ran = true;
    });
    assert_eq!(result, Err(super::Error::Denied));
    assert!(!ran);
    assert_eq!(
        gate.pop_event().unwrap().kind,
        crate::guardian_f::event::EventKind::Denied
    );
}

#[test]
fn request_cannot_lie_about_point_or_identity() {
    let mut gate = IntegrationCoordinator::new();
    let mut backend = FakeBackend::active(true);
    assert!(gate.activate(&backend, 1).is_ok());
    let mut bad = request();
    bad.subsystem = Subsystem::Network;
    assert_eq!(
        gate.authorize(&mut backend, bad, &context(), 2),
        Err(super::Error::InvalidRequest)
    );
    bad = request();
    bad.subject = 8;
    assert_eq!(
        gate.authorize(&mut backend, bad, &context(), 2),
        Err(super::Error::InvalidRequest)
    );
}

#[test]
fn lockdown_tightens_backend_and_blocks_future_operations() {
    let mut gate = IntegrationCoordinator::new();
    let mut backend = FakeBackend::active(true);
    assert!(gate.activate(&backend, 1).is_ok());
    let admin = AdminPrincipal {
        id: 1,
        rights: AdminRights::LOCKDOWN,
        generation: 1,
    };
    assert!(
        gate.emergency_lockdown(&mut backend, admin, true, 2)
            .is_ok()
    );
    assert_eq!(gate.status().state, SecurityState::Lockdown);
    assert_eq!(
        gate.authorize(&mut backend, request(), &context(), 3),
        Err(super::Error::Inactive)
    );
}

#[test]
fn lockdown_recovery_requires_explicit_rights() {
    let mut gate = IntegrationCoordinator::new();
    let mut backend = FakeBackend::active(true);
    assert!(gate.activate(&backend, 1).is_ok());
    let admin = AdminPrincipal {
        id: 2,
        rights: AdminRights::LOCKDOWN.union(AdminRights::RECOVERY),
        generation: 1,
    };
    assert!(
        gate.emergency_lockdown(&mut backend, admin, true, 2)
            .is_ok()
    );
    assert!(
        gate.recover(admin, true, RecoveryOperation::ReadStatus, 3)
            .is_ok()
    );
    assert_eq!(
        gate.recover(admin, true, RecoveryOperation::RepairStorage, 4),
        Err(super::Error::ControlPlane)
    );
    assert_eq!(
        gate.authorize(&mut backend, request(), &context(), 5),
        Err(super::Error::Inactive)
    );
}
