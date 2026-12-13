use super::{
    error::{Error, Result},
    identity::ProcessIdentity,
};
use crate::guardian_c::{context::GuardContext, domain::Domain};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessRequest {
    pub identity: ProcessIdentity,
    pub guard: GuardContext,
}
impl ProcessRequest {
    pub const fn validate(self) -> Result<()> {
        if matches!(self.guard.domain, Domain::Process) {
            Ok(())
        } else {
            Err(Error::ContextMismatch)
        }
    }
}
