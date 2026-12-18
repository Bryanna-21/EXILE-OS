//! DMA admission requires positive per-device IOMMU evidence. The default is deny.
use crate::{dma::DmaConstraints, e2::device_id::DeviceId};

/// Positive per-device isolation proof required before DMA admission.
pub trait DmaIsolationEvidence {
    fn device_is_iommu_isolated(&self, device: DeviceId) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaAdmissionError {
    IommuEvidenceMissing,
    InvalidConstraints,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaGrant {
    device: DeviceId,
    constraints: DmaConstraints,
}

impl DmaGrant {
    pub const fn device(&self) -> DeviceId {
        self.device
    }

    pub const fn constraints(&self) -> DmaConstraints {
        self.constraints
    }
}

pub fn admit_dma<E: DmaIsolationEvidence>(
    device: DeviceId,
    constraints: DmaConstraints,
    evidence: &E,
) -> Result<DmaGrant, DmaAdmissionError> {
    constraints
        .validate()
        .map_err(|_| DmaAdmissionError::InvalidConstraints)?;
    if !evidence.device_is_iommu_isolated(device) {
        return Err(DmaAdmissionError::IommuEvidenceMissing);
    }
    Ok(DmaGrant {
        device,
        constraints,
    })
}

pub const DMA_DEFAULT_DENY: bool = true;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2::device_id::{BusKind, DeviceId};

    struct Iommu(bool);

    impl DmaIsolationEvidence for Iommu {
        fn device_is_iommu_isolated(&self, _: DeviceId) -> bool {
            self.0
        }
    }

    #[test]
    fn dma_defaults_to_deny_and_requires_per_device_iommu_evidence() {
        let device = DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap();
        let constraints = DmaConstraints {
            alignment: 4096,
            max_address: 0xffff_ffff,
            boundary: 0,
        };
        assert_eq!(
            admit_dma(device, constraints, &Iommu(false)),
            Err(DmaAdmissionError::IommuEvidenceMissing)
        );
        assert!(admit_dma(device, constraints, &Iommu(true)).is_ok());
        assert!(DMA_DEFAULT_DENY);
    }
}
