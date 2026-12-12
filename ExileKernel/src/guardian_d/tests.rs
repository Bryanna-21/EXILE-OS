use super::*;
use crate::guardian_b::{GuardianEngine, Policy, SecurityMode, ids::SubjectId, subject::Subject};
use crate::guardian_c::{domain::Domain, registry::GuardRegistry};
fn ident(id: u32, inc: u32) -> ProcessIdentity {
    ProcessIdentity::new(
        Subject::new(SubjectId::new(id).unwrap(), 1, inc),
        trust::TrustLevel::Constrained,
    )
    .unwrap()
}
fn record(id: u32) -> process::ProcessRecord {
    process::ProcessRecord::new(
        ident(id, 1),
        CapabilitySet::NONE
            .with(Capability::Execute)
            .with(Capability::MemoryShare)
            .with(Capability::ServiceRegister)
            .with(Capability::IpcSend)
            .with(Capability::IpcReceive),
        ResourceLimits::new(100, 8, 4, 4096),
    )
}
fn running_record(id: u32) -> process::ProcessRecord {
    let mut p = record(id);
    p.transition(state::ProcessState::Runnable).unwrap();
    p
}
fn service_owner(id: u32) -> process::ProcessRecord {
    let mut p = record(id);
    p.transition(state::ProcessState::Runnable).unwrap();
    p
}
#[test]
fn identity_rejects_zero_incarnation() {
    assert_eq!(
        ProcessIdentity::new(
            Subject::new(SubjectId::new(1).unwrap(), 1, 0),
            trust::TrustLevel::Untrusted
        ),
        Err(Error::InvalidIdentity)
    );
}
#[test]
fn incarnation_prevents_pid_reuse_confusion() {
    assert!(!ident(4, 1).same_instance(ident(4, 2)));
}
#[test]
fn capability_set_is_explicit() {
    let c = CapabilitySet::NONE.with(Capability::IpcSend);
    assert!(c.contains(Capability::IpcSend));
    assert!(!c.contains(Capability::IpcReceive));
}
#[test]
fn capability_ceiling_rejects_escalation() {
    let c = CapabilitySet::NONE.with(Capability::Execute);
    assert!(!c.with(Capability::ServiceAdmin).is_subset_of(c));
}
#[test]
fn trust_does_not_exceed_ceiling() {
    assert!(!trust::TrustLevel::System.may_request(trust::TrustLevel::Verified));
}
#[test]
fn process_registry_rejects_duplicate() {
    let mut r = registry::ProcessRegistry::new();
    r.register(record(1)).unwrap();
    assert_eq!(r.register(record(1)), Err(Error::DuplicateIdentity));
}
#[test]
fn process_registry_rejects_overlapping_pid_incarnations() {
    let mut r = registry::ProcessRegistry::new();
    r.register(record(2)).unwrap();
    let other = process::ProcessRecord::new(
        ident(2, 2),
        CapabilitySet::NONE,
        ResourceLimits::new(1, 1, 1, 1),
    );
    assert_eq!(r.register(other), Err(Error::DuplicateIdentity));
}
#[test]
fn process_registry_requires_exact_incarnation() {
    let mut r = registry::ProcessRegistry::new();
    r.register(record(2)).unwrap();
    assert!(r.find(ident(2, 2)).is_none());
}
#[test]
fn process_registry_removes_exact_record() {
    let mut r = registry::ProcessRegistry::new();
    r.register(record(3)).unwrap();
    assert!(r.remove(ident(3, 1)).is_ok());
    assert_eq!(r.len(), 0);
}
#[test]
fn lifecycle_rejects_invalid_transition() {
    let mut p = record(4);
    assert_eq!(
        p.transition(state::ProcessState::Terminating),
        Err(Error::ProcessNotRunnable)
    );
}
#[test]
fn process_may_enter_restricted_state() {
    let mut p = record(5);
    p.transition(state::ProcessState::Restricted).unwrap();
    assert!(!p.state.may_execute());
    assert!(p.state.may_communicate());
}
#[test]
fn accounting_charge_is_atomic_on_limit_failure() {
    let mut u = accounting::ResourceUsage::default();
    let d = accounting::ResourceUsage {
        cpu_ticks: 101,
        memory_pages: 0,
        handles: 0,
        ipc_bytes: 0,
    };
    assert_eq!(
        u.charge(d, ResourceLimits::new(100, 1, 1, 1)),
        Err(Error::LimitExceeded)
    );
    assert_eq!(u.cpu_ticks, 0);
}
#[test]
fn accounting_release_cannot_refund_cpu_or_ipc_quota() {
    let mut u = accounting::ResourceUsage::default();
    u.charge(
        accounting::ResourceUsage {
            cpu_ticks: 90,
            ipc_bytes: 10,
            ..Default::default()
        },
        ResourceLimits::new(100, 1, 1, 100),
    )
    .unwrap();
    assert_eq!(
        u.release(accounting::ResourceUsage {
            cpu_ticks: 1,
            ..Default::default()
        }),
        Err(Error::InvalidRelease)
    );
    assert_eq!(u.cpu_ticks, 90);
    assert_eq!(u.ipc_bytes, 10);
}
#[test]
fn accounting_release_rejects_underflow() {
    let mut u = accounting::ResourceUsage::default();
    assert_eq!(
        u.release(accounting::ResourceUsage {
            cpu_ticks: 1,
            ..Default::default()
        }),
        Err(Error::AccountingUnderflow)
    );
}
#[test]
fn execution_requires_verified_image() {
    let mut p = record(6);
    p.transition(state::ProcessState::Runnable).unwrap();
    let x = execution::ExecutionProfile {
        image_verified: false,
        executable: true,
        requested: CapabilitySet::NONE,
        ceiling: CapabilitySet::NONE,
    };
    assert_eq!(x.validate(p), Err(Error::UnsignedImage));
}
#[test]
fn execution_requires_execute_capability() {
    let mut p = record(7);
    p.transition(state::ProcessState::Runnable).unwrap();
    p.capabilities = CapabilitySet::NONE;
    let x = execution::ExecutionProfile {
        image_verified: true,
        executable: true,
        requested: CapabilitySet::NONE,
        ceiling: CapabilitySet::NONE,
    };
    assert_eq!(x.validate(p), Err(Error::CapabilityDenied));
}
#[test]
fn service_registry_rejects_impersonating_duplicate_id() {
    let mut s = service_registry::ServiceRegistry::new();
    let owner_a = service_owner(8);
    let owner_b = service_owner(9);
    let a = service::ServiceIdentity::new(owner_a.identity, 7, 1, trust::TrustLevel::Constrained)
        .unwrap();
    let b = service::ServiceIdentity::new(owner_b.identity, 7, 2, trust::TrustLevel::Constrained)
        .unwrap();
    s.register(a, owner_a).unwrap();
    assert_eq!(s.register(b, owner_b), Err(Error::DuplicateIdentity));
}
#[test]
fn service_trust_cannot_exceed_owner() {
    assert_eq!(
        service::ServiceIdentity::new(ident(10, 1), 3, 1, trust::TrustLevel::System),
        Err(Error::ServiceImpersonation)
    );
}
#[test]
fn service_registry_requires_generation() {
    let mut s = service_registry::ServiceRegistry::new();
    let a =
        service::ServiceIdentity::new(ident(10, 1), 9, 1, trust::TrustLevel::Constrained).unwrap();
    s.register(a, service_owner(10)).unwrap();
    assert_eq!(s.resolve(9, 2), Err(Error::ServiceNotRegistered));
}
fn endpoint() -> endpoint::IpcEndpoint {
    endpoint::IpcEndpoint::new(
        2,
        ident(12, 1).subject(),
        endpoint::EndpointRights::SEND.union(endpoint::EndpointRights::RECEIVE),
        128,
        3,
    )
    .unwrap()
}
fn message() -> message::IpcMessage {
    message::IpcMessage {
        sender: ident(11, 1).subject(),
        receiver: ident(12, 1).subject(),
        endpoint_id: 2,
        endpoint_generation: 3,
        sequence: 1,
        byte_len: 64,
    }
}
#[test]
fn ipc_accepts_bound_sender() {
    assert!(ipc::authorize_send(endpoint(), message(), running_record(11)).is_ok());
    assert!(ipc::authorize_receive(endpoint(), message(), running_record(12)).is_ok());
}
#[test]
fn ipc_rejects_sender_impersonation() {
    let mut m = message();
    m.sender = ident(99, 1).subject();
    assert_eq!(
        ipc::authorize_send(endpoint(), m, running_record(11)),
        Err(Error::ServiceImpersonation)
    );
}
#[test]
fn ipc_rejects_oversized_message() {
    let mut m = message();
    m.byte_len = 129;
    assert_eq!(
        ipc::authorize_send(endpoint(), m, running_record(11)),
        Err(Error::MessageTooLarge)
    );
}
#[test]
fn ipc_rejects_stale_endpoint_generation() {
    let mut m = message();
    m.endpoint_generation = 4;
    assert_eq!(
        ipc::authorize_send(endpoint(), m, state::ProcessState::Runnable),
        Err(Error::InvalidMessage)
    );
}
#[test]
fn ipc_rejects_sender_without_capability() {
    let mut p = running_record(11);
    p.capabilities = p.capabilities.without(Capability::IpcSend);
    assert_eq!(
        ipc::authorize_send(endpoint(), message(), p),
        Err(Error::CapabilityDenied)
    );
}
#[test]
fn ipc_rejects_zero_sequence() {
    let mut m = message();
    m.sequence = 0;
    assert_eq!(
        ipc::authorize_send(endpoint(), m, state::ProcessState::Runnable),
        Err(Error::InvalidMessage)
    );
}
#[test]
fn ipc_rejects_terminating_process() {
    assert_eq!(
        {
            let mut p = running_record(11);
            p.transition(state::ProcessState::Terminating).unwrap();
            ipc::authorize_send(endpoint(), message(), p)
        },
        Err(Error::ProcessNotRunnable)
    );
}
#[test]
fn isolation_requires_both_capabilities() {
    let a = record(13);
    let mut b = record(14);
    b.capabilities = CapabilitySet::NONE;
    let g = isolation::ShareGrant {
        owner: a.identity.subject(),
        recipient: b.identity.subject(),
        resource_id: 1,
        generation: 1,
        writable: false,
    };
    assert_eq!(g.validate(a, b), Err(Error::CapabilityDenied));
}
#[test]
fn behaviour_response_is_advisory_not_destructive() {
    let s = response::classify(40, 0, 0);
    assert_eq!(
        response::recommendation(s),
        response::Response::RequestAdministratorReview
    );
}
#[test]
fn process_authorization_uses_phase_c_and_fails_closed() {
    let mut e = GuardianEngine::new(Policy::new(), SecurityMode::Enforce);
    let mut r = GuardRegistry::new();
    r.register(Domain::Process).unwrap();
    assert!(r.activate());
    let id = ident(15, 1);
    let access = crate::guardian_b::AccessContext::new(
        id.subject(),
        crate::guardian_b::resource::Resource::new(
            crate::guardian_b::ids::ResourceId::new(1).unwrap(),
            crate::guardian_b::resource::Class::Data,
            1,
        ),
        crate::guardian_b::operation::Operation::new(
            crate::guardian_b::ids::OperationId::new(1).unwrap(),
            crate::guardian_b::operation::Kind::Execute,
        ),
        1,
    );
    let c = crate::guardian_c::context::GuardContext::new(
        Domain::Process,
        access,
        crate::guardian_c::epoch::RequestEpoch(1),
    );
    assert_eq!(
        enforcement::authorize_process(&mut e, &r, c),
        Err(Error::PolicyDenied)
    );
}
