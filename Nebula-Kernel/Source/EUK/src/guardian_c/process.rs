use super::{
    broker, context::GuardContext, domain::Domain, error::Result, permit::Permit,
    registry::GuardRegistry,
};
use crate::guardian_b::GuardianEngine;
pub fn authorize(
    engine: &mut GuardianEngine,
    registry: &GuardRegistry,
    context: GuardContext,
) -> Result<Permit> {
    broker::authorize(engine, registry, context, Domain::Process)
}
