use super::{
    capability::{Capability, CapabilitySet},
    error::{Error, Result},
    process::ProcessRecord,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionProfile {
    pub image_verified: bool,
    pub executable: bool,
    pub requested: CapabilitySet,
    pub ceiling: CapabilitySet,
}
impl ExecutionProfile {
    pub const fn validate(self, p: ProcessRecord) -> Result<()> {
        if !self.image_verified {
            return Err(Error::UnsignedImage);
        }
        if !self.executable || !p.state.may_execute() {
            return Err(Error::ExecutionDenied);
        }
        if !self.requested.is_subset_of(self.ceiling)
            || !self.requested.is_subset_of(p.capabilities)
        {
            return Err(Error::CapabilityDenied);
        }
        if !p.capabilities.contains(Capability::Execute) {
            return Err(Error::CapabilityDenied);
        }
        Ok(())
    }
}
