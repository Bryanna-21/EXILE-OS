use super::{
    context::GuardContext,
    domain::Domain,
    epoch::PolicyEpoch,
    error::{Error, Result},
    permit::Permit,
    registry::GuardRegistry,
    validation,
};
use crate::guardian_b::{Decision, GuardianEngine};
pub fn authorize(
    engine: &mut GuardianEngine,
    registry: &GuardRegistry,
    context: GuardContext,
    expected: Domain,
) -> Result<Permit> {
    if context.domain != expected {
        return Err(Error::DomainMismatch);
    }
    validation::validate(&context)?;
    if !registry.is_enabled(expected) {
        return Err(Error::NotRegistered);
    }
    match engine.authorize(&context.access) {
        Decision::Allow(rule) => Ok(Permit::issue(
            context,
            rule,
            PolicyEpoch(engine.state().generation),
        )),
        Decision::Deny(reason) => Err(Error::Denied(reason)),
    }
}
