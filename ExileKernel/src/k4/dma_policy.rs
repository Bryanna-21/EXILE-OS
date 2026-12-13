//! DMA admission requires positive per-device IOMMU evidence. The default is deny.
use crate::{dma::DmaConstraints, e2::device_id::DeviceId};
use super::device_capabilities::DmaIsolationEvidence;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaAdmissionError { IommuEvidenceMissing, InvalidConstraints }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaGrant { device: DeviceId, constraints: DmaConstraints }
impl DmaGrant {
    pub const fn device(&self) -> DeviceId { self.device }
    pub const fn constraints(&self) -> DmaConstraints { self.constraints }
}
pub fn admit_dma<E: DmaIsolationEvidence>(device: DeviceId, constraints: DmaConstraints, evidence: &E) -> Result<DmaGrant, DmaAdmissionError> {
    constraints.validate().map_err(|_| DmaAdmissionError::InvalidConstraints)?;
    if !evidence.device_is_iommu_isolated(device) { return Err(DmaAdmissionError::IommuEvidenceMissing); }
    Ok(DmaGrant { device, constraints })
}
pub const DMA_DEFAULT_DENY: bool = true;
