use super::{
    capability::CapabilitySet,
    error::{Error, Result},
    identity::ProcessIdentity,
    trust::TrustLevel,
};
use crate::guardian_b::subject::Subject;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceIdentity {
    pub owner: ProcessIdentity,
    pub service_id: u32,
    pub generation: u32,
    pub trust: TrustLevel,
}
impl ServiceIdentity {
    pub const fn new(
        owner: ProcessIdentity,
        id: u32,
        generation: u32,
        trust: TrustLevel,
    ) -> Result<Self> {
        if id == 0 || generation == 0 {
            Err(Error::InvalidIdentity)
        } else if !trust.may_request(owner.trust()) {
            Err(Error::ServiceImpersonation)
        } else {
            Ok(Self {
                owner,
                service_id: id,
                generation,
                trust,
            })
        }
    }
    pub const fn subject(self) -> Subject {
        self.owner.subject()
    }
    pub const fn same_instance(self, o: Self) -> bool {
        self.service_id == o.service_id
            && self.generation == o.generation
            && self.owner.same_instance(o.owner)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceProfile {
    pub capabilities: CapabilitySet,
    pub trust_ceiling: TrustLevel,
}
