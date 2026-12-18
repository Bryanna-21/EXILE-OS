use super::{
    capability::Capability,
    error::{Error, Result},
    process::ProcessRecord,
};
use crate::guardian_b::subject::Subject;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareGrant {
    pub owner: Subject,
    pub recipient: Subject,
    pub resource_id: u32,
    pub generation: u32,
    pub writable: bool,
}
impl ShareGrant {
    pub const fn validate(self, o: ProcessRecord, r: ProcessRecord) -> Result<()> {
        if self.owner.id.get() != o.identity.id().get()
            || self.owner.incarnation != o.identity.incarnation()
            || self.recipient.id.get() != r.identity.id().get()
            || self.recipient.incarnation != r.identity.incarnation()
            || self.resource_id == 0
            || self.generation == 0
        {
            return Err(Error::IsolationDenied);
        }
        if !o.capabilities.contains(Capability::MemoryShare)
            || !r.capabilities.contains(Capability::MemoryShare)
        {
            return Err(Error::CapabilityDenied);
        }
        Ok(())
    }
}
