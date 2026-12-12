use super::*;
use crate::guardian_b::{
    Decision, DenialReason, GuardianEngine, Policy, SecurityMode,
    ids::{OperationId, ResourceId, SubjectId},
    operation::{Kind, Operation},
    resource::{Class, Resource},
    subject::Subject,
};
fn context(domain: Domain, class: Class) -> GuardContext {
    let subject = Subject::new(SubjectId::new(1).unwrap(), 1, 1);
    let resource = Resource::new(ResourceId::new(2).unwrap(), class, 1);
    let operation = Operation::new(OperationId::new(3).unwrap(), Kind::Read);
    let access = crate::guardian_b::AccessContext::new(subject, resource, operation, 7);
    GuardContext::new(domain, access, epoch::RequestEpoch(7))
}
#[test]
fn registry_starts_disabled() {
    assert!(!registry::GuardRegistry::new().is_enabled(Domain::Kernel));
}
#[test]
fn registry_registration_is_explicit() {
    let mut r = registry::GuardRegistry::new();
    r.register(Domain::Device).unwrap();
    assert!(!r.is_enabled(Domain::Device));
    assert!(r.activate());
    assert!(r.is_enabled(Domain::Device));
}
#[test]
fn duplicate_registration_fails() {
    let mut r = registry::GuardRegistry::new();
    r.register(Domain::Service).unwrap();
    assert_eq!(r.register(Domain::Service), Err(error::Error::Duplicate));
}
#[test]
fn locked_registry_rejects_registration() {
    let mut r = registry::GuardRegistry::new();
    r.lock();
    assert_eq!(r.register(Domain::Kernel), Err(error::Error::Locked));
}
#[test]
fn domain_resource_class_is_checked() {
    let c = context(Domain::Device, Class::Memory);
    assert_eq!(validation::validate(&c), Err(error::Error::DomainMismatch));
}
#[test]
fn request_epoch_must_match_access_epoch() {
    let mut c = context(Domain::Kernel, Class::Memory);
    c.request_epoch = epoch::RequestEpoch(8);
    assert_eq!(validation::validate(&c), Err(error::Error::ContextMismatch));
}
#[test]
fn dormant_engine_never_issues_permit() {
    let mut e = GuardianEngine::new(Policy::new(), SecurityMode::Enforce);
    let mut r = registry::GuardRegistry::new();
    r.register(Domain::Kernel).unwrap();
    assert!(r.activate());
    let c = context(Domain::Kernel, Class::Memory);
    assert!(kernel::authorize(&mut e, &r, c).is_err());
}
#[test]
fn domain_facade_rejects_wrong_domain() {
    let mut e = GuardianEngine::new(Policy::new(), SecurityMode::Enforce);
    let mut r = registry::GuardRegistry::new();
    r.register(Domain::Device).unwrap();
    assert!(r.activate());
    let c = context(Domain::Device, Class::Device);
    assert_eq!(
        kernel::authorize(&mut e, &r, c).err(),
        Some(error::Error::DomainMismatch)
    );
}
#[test]
fn state_counts_registered_domains() {
    let mut r = registry::GuardRegistry::new();
    r.register(Domain::Kernel).unwrap();
    r.register(Domain::Process).unwrap();
    assert!(r.activate());
    let s = state::GuardState::from_registry(&r);
    assert_eq!(s.registered_domains, 2);
}
#[test]
fn guard_lifecycle_requires_registry_ready() {
    let mut l = lifecycle::Lifecycle::new();
    assert!(!l.activate(false));
    assert!(l.activate(true));
}
#[test]
fn lifecycle_lock_is_sticky() {
    let mut l = lifecycle::Lifecycle::new();
    l.lock();
    assert!(!l.activate(true));
    assert_eq!(l.phase(), lifecycle::Phase::Locked);
}
#[test]
fn policy_bridge_preserves_denial() {
    assert_eq!(
        policy_bridge::denial(Decision::Deny(DenialReason::NoRule)),
        Err(error::Error::Denied(DenialReason::NoRule))
    );
}
#[test]
fn domain_classes_are_distinct() {
    assert_ne!(
        Domain::Kernel.resource_class(),
        Domain::Device.resource_class()
    );
}

#[test]
fn registry_cannot_activate_empty() {
    let mut r = registry::GuardRegistry::new();
    assert!(!r.activate());
}
#[test]
fn activated_registry_rejects_new_domains() {
    let mut r = registry::GuardRegistry::new();
    r.register(Domain::Kernel).unwrap();
    assert!(r.activate());
    assert_eq!(r.register(Domain::Device), Err(error::Error::Locked));
}

#[test]
fn denied_mediation_never_executes_operation() {
    let mut engine = GuardianEngine::new(Policy::new(), SecurityMode::Enforce);
    let mut registry = registry::GuardRegistry::new();
    registry.register(Domain::Kernel).unwrap();
    assert!(registry.activate());
    let context = context(Domain::Kernel, Class::Memory);
    let mut executed = false;
    let result = mediate(&mut engine, &registry, context, Domain::Kernel, || {
        executed = true;
        99u32
    });
    assert!(result.is_err());
    assert!(!executed);
}
