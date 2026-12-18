use super::{
    broker,
    context::GuardContext,
    domain::Domain,
    error::{Error, Result},
    receipt::Receipt,
    registry::GuardRegistry,
};
use crate::guardian_b::GuardianEngine;
pub fn mediate<T, F: FnOnce() -> T>(
    engine: &mut GuardianEngine,
    registry: &GuardRegistry,
    context: GuardContext,
    domain: Domain,
    operation: F,
) -> Result<(T, Receipt)> {
    let permit = broker::authorize(engine, registry, context, domain)?;
    let receipt = permit.consume(
        context,
        super::epoch::PolicyEpoch(engine.state().generation),
    )?;
    let value = operation();
    Ok((value, receipt))
}
