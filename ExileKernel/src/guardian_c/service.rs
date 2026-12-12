use crate::guardian_b::GuardianEngine;
use super::{broker, context::GuardContext, domain::Domain, error::Result, permit::Permit, registry::GuardRegistry};
pub fn authorize(engine: &mut GuardianEngine, registry: &GuardRegistry, context: GuardContext) -> Result<Permit> {
    broker::authorize(engine, registry, context, Domain::Service)
}
