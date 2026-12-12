use super::error::{Error, Result};
use crate::guardian_b::{GuardianEngine, ids::Generation};
use crate::guardian_c::{
    broker, context::GuardContext, domain::Domain, epoch::PolicyEpoch, error::Error as CE,
    receipt::Receipt, registry::GuardRegistry,
};
fn map_error(e: CE) -> Error {
    match e {
        CE::ContextMismatch => Error::ContextMismatch,
        CE::StalePolicy => Error::StalePolicy,
        _ => Error::PolicyDenied,
    }
}
pub fn authorize_process(
    e: &mut GuardianEngine,
    r: &GuardRegistry,
    c: GuardContext,
) -> Result<Receipt> {
    let p = broker::authorize(e, r, c, Domain::Process).map_err(map_error)?;
    p.consume(c, PolicyEpoch(Generation(e.state().generation)))
        .map_err(map_error)
}
pub fn authorize_service(
    e: &mut GuardianEngine,
    r: &GuardRegistry,
    c: GuardContext,
) -> Result<Receipt> {
    let p = broker::authorize(e, r, c, Domain::Service).map_err(map_error)?;
    p.consume(c, PolicyEpoch(Generation(e.state().generation)))
        .map_err(map_error)
}
