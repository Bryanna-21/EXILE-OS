use super::{
    context::AccessContext,
    decision::{Decision, DenialReason},
    policy::Policy,
    rule::Effect,
};
pub fn evaluate(p: &Policy, c: &AccessContext) -> Decision {
    let mut found = None;
    for i in 0..p.len() {
        if let Some(r) = p.get(i) {
            if r.matches(c) {
                found = Some(r)
            }
        }
    }
    match found {
        Some(r) if r.effect == Effect::Allow => Decision::Allow(r.id),
        Some(_) => Decision::Deny(DenialReason::ExplicitDeny),
        None => Decision::Deny(DenialReason::NoRule),
    }
}
