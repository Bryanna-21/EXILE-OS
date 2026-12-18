use super::*;
fn admin() -> admin::AdminPrincipal {
    admin::AdminPrincipal {
        id: 7,
        generation: 1,
        rights: admin::AdminRights::POLICY
            .union(admin::AdminRights::LOCKDOWN)
            .union(admin::AdminRights::RECOVERY),
    }
}
#[test]
fn monitor_is_bounded() {
    let mut m = monitor::ThreatMonitor::new();
    for i in 0..128 {
        let _ = m.record(event::SecurityEvent {
            subsystem: event::Subsystem::Network,
            kind: event::EventKind::Denied,
            severity: 1,
            subject: 2,
            object: 3,
            tick: i,
        });
    }
    assert_eq!(m.len(), 128);
    assert_eq!(
        m.record(event::SecurityEvent {
            subsystem: event::Subsystem::Network,
            kind: event::EventKind::Denied,
            severity: 1,
            subject: 2,
            object: 3,
            tick: 129
        }),
        Err(Error::Capacity)
    );
    assert_eq!(m.dropped(), 1);
}
#[test]
fn classifier_escalates_repeated_denials() {
    let e = event::SecurityEvent {
        subsystem: event::Subsystem::Ipc,
        kind: event::EventKind::Denied,
        severity: 1,
        subject: 1,
        object: 2,
        tick: 1,
    };
    assert_eq!(
        classification::classify(e, 40),
        classification::ThreatClass::HighRisk
    );
}
#[test]
fn policy_update_requires_auth_and_version() {
    let mut p = policy::PolicyStore::new();
    let r = policy::ControlRule {
        subsystem: 1,
        operation: 1,
        allow: true,
        subject: 0,
    };
    assert_eq!(p.replace(1, &[r], false), Err(Error::Unauthorized));
    assert_eq!(p.replace(9, &[r], true), Err(Error::StaleVersion));
    assert_eq!(p.replace(1, &[r], true), Ok(2));
    assert!(p.evaluate(1, 1, 55));
}
#[test]
fn policy_rejects_invalid_rule_atomically() {
    let mut p = policy::PolicyStore::new();
    let bad = policy::ControlRule {
        subsystem: 0,
        operation: 1,
        allow: true,
        subject: 0,
    };
    assert_eq!(p.replace(1, &[bad], true), Err(Error::InvalidPolicy));
    assert_eq!(p.version(), 1);
}
#[test]
fn lockdown_preserves_recovery_reads() {
    let mut l = lockdown::Lockdown::new();
    l.activate().unwrap();
    l.emergency().unwrap();
    assert!(l.recovery_allowed(lockdown::RecoveryOperation::ReadStatus));
    assert!(!l.recovery_allowed(lockdown::RecoveryOperation::RepairStorage));
    assert_eq!(l.begin_recovery(false), Err(Error::RecoveryDenied));
    l.begin_recovery(true).unwrap();
    assert_eq!(l.state(), status::SecurityState::Recovery);
    assert!(l.recovery_allowed(lockdown::RecoveryOperation::RepairStorage));
}
#[test]
fn control_plane_requires_admin_for_lockdown() {
    let mut c = control::ControlPlane::new();
    c.activate(1).unwrap();
    let weak = admin::AdminPrincipal {
        id: 8,
        generation: 1,
        rights: admin::AdminRights::STATUS,
    };
    assert_eq!(
        c.emergency_lockdown(weak, true, 2),
        Err(Error::Unauthorized)
    );
    c.emergency_lockdown(admin(), true, 2).unwrap();
    assert_eq!(c.status.state, status::SecurityState::Lockdown);
}
#[test]
fn security_log_is_bounded_and_sequenced() {
    let mut l = logging::SecurityLog::new();
    let e = event::SecurityEvent {
        subsystem: event::Subsystem::Kernel,
        kind: event::EventKind::Denied,
        severity: 1,
        subject: 1,
        object: 2,
        tick: 3,
    };
    assert_eq!(l.append(e), Ok(1));
    assert_eq!(l.pop().unwrap().sequence, 1);
}
#[test]
fn evidence_classes_are_not_conflated() {
    let host = evidence::EvidenceRecord {
        class: evidence::EvidenceClass::HostUnit,
        suite: 1,
        passed: true,
        count: 10,
        commit: [0; 20],
    };
    assert!(!validation::hardware_claim_supported(&[host]));
    assert_eq!(validation::missing(&[host]), 2);
}
#[test]
fn integration_receipt_emits_denial_event() {
    let r = integration::IntegrationReceipt {
        request: integration::SecurityRequest {
            point: integration::EnforcementPoint::NetworkIngress,
            subsystem: event::Subsystem::Network,
            subject: 1,
            object: 2,
            operation: 3,
        },
        decision: integration::GateDecision::Deny,
        policy_version: 1,
    };
    assert_eq!(r.event(9).kind, event::EventKind::Denied);
}

#[test]
fn read_only_recovery_does_not_change_security_state() {
    let mut c = control::ControlPlane::new();
    c.activate(1).unwrap();
    c.emergency_lockdown(admin(), true, 2).unwrap();
    c.recover(admin(), true, lockdown::RecoveryOperation::ReadStatus, 3)
        .unwrap();
    assert_eq!(c.lockdown.state(), status::SecurityState::Lockdown);
    c.recover(
        admin(),
        true,
        lockdown::RecoveryOperation::LoadRecoveryPolicy,
        4,
    )
    .unwrap();
    assert_eq!(c.lockdown.state(), status::SecurityState::Recovery);
    assert!(
        c.recover(admin(), true, lockdown::RecoveryOperation::RepairStorage, 5)
            .is_ok()
    );
}

#[test]
fn policy_mutation_is_frozen_during_lockdown() {
    let mut c = control::ControlPlane::new();
    c.activate(1).unwrap();
    c.emergency_lockdown(admin(), true, 2).unwrap();
    let rule = policy::ControlRule {
        subsystem: 1,
        operation: 1,
        allow: true,
        subject: 0,
    };
    assert_eq!(
        c.update_policy(admin(), true, 1, &[rule]),
        Err(Error::Locked)
    );
}
