use super::{domain::Domain, epoch::RequestEpoch};
use crate::guardian_b::AccessContext;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardContext {
    pub domain: Domain,
    pub access: AccessContext,
    pub request_epoch: RequestEpoch,
}
impl GuardContext {
    pub const fn new(domain: Domain, access: AccessContext, request_epoch: RequestEpoch) -> Self {
        Self {
            domain,
            access,
            request_epoch,
        }
    }
}
