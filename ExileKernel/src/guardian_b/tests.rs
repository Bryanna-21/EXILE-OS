use super::*;
use super::{
    operation::{Kind, Operation},
    resource::{Class, Resource},
    subject::Subject,
};
fn ctx() -> (AccessContext, Rule) {
    let s = Subject::new(SubjectId::new(1).unwrap(), 1, 1);
    let r = Resource::new(ResourceId::new(2).unwrap(), Class::Memory, 1);
    let o = Operation::new(OperationId::new(3).unwrap(), Kind::Read);
    (
        AccessContext::new(s, r, o, 0),
        Rule::new(1, s, r, o, Effect::Allow).unwrap(),
    )
}
#[test]
fn zero_id_denies() {
    assert!(SubjectId::new(0).is_err());
}
#[test]
fn empty_policy_denies() {
    let (c, _) = ctx();
    assert_eq!(
        evaluator::evaluate(&Policy::new(), &c),
        Decision::Deny(DenialReason::NoRule)
    );
}
#[test]
fn exact_policy_allows() {
    let (c, r) = ctx();
    let mut p = Policy::new();
    p.add(r).unwrap();
    assert!(evaluator::evaluate(&p, &c).allowed());
}
#[test]
fn identity_incarnation_is_bound() {
    let (c, r) = ctx();
    let mut p = Policy::new();
    p.add(r).unwrap();
    let s = Subject::new(c.subject.id, 1, 2);
    let q = AccessContext::new(s, c.resource, c.operation, 0);
    assert!(!evaluator::evaluate(&p, &q).allowed());
}
#[test]
fn lifecycle_starts_dormant() {
    assert_eq!(
        lifecycle::Lifecycle::new().phase(),
        lifecycle::Phase::Dormant
    );
}
#[test]
fn lifecycle_requires_verified() {
    let mut l = lifecycle::Lifecycle::new();
    assert_eq!(l.activate(false), Err(error::Error::Trust));
}
#[test]
fn lifecycle_lockdown() {
    let mut l = lifecycle::Lifecycle::new();
    l.lock();
    assert_eq!(l.phase(), lifecycle::Phase::Locked);
}
#[test]
fn duplicate_rule_fails() {
    let (_, r) = ctx();
    let mut p = Policy::new();
    p.add(r).unwrap();
    assert_eq!(p.add(r), Err(error::Error::Duplicate));
}
#[test]
fn stale_update_fails() {
    let mut s = store::Store::new(Policy::new());
    let a = s.stage(Policy::new()).unwrap();
    let b = s.stage(Policy::new()).unwrap();
    s.commit(a).unwrap();
    assert_eq!(s.commit(b), Err(error::Error::Stale));
}
#[test]
fn audit_bounded_and_faulted() {
    let mut a = audit::Audit::new();
    let (c, _) = ctx();
    for _ in 0..audit::CAPACITY {
        a.push(
            Decision::Deny(DenialReason::Dormant),
            &c,
            ids::Generation(0),
        )
        .unwrap();
    }
    assert_eq!(
        a.push(
            Decision::Deny(DenialReason::Dormant),
            &c,
            ids::Generation(0)
        ),
        Err(error::Error::Audit)
    );
    assert!(a.faulted());
}
#[test]
fn engine_dormant_denies() {
    let (c, _) = ctx();
    let mut e = GuardianEngine::new(Policy::new(), SecurityMode::Enforce);
    assert_eq!(e.authorize(&c), Decision::Deny(DenialReason::Dormant));
}
#[test]
fn modes_cannot_relax() {
    assert!(!SecurityMode::Learning.tightens(SecurityMode::Enforce));
}
#[test]
fn checked_generation() {
    assert_eq!(ids::Generation(4).next().unwrap().0, 5);
}

#[test]
fn only_enforce_mode_can_authorize() {
    assert!(!SecurityMode::Learning.authorizes());
    assert!(!SecurityMode::AuditOnly.authorizes());
    assert!(SecurityMode::Enforce.authorizes());
    assert!(!SecurityMode::Lockdown.authorizes());
}
