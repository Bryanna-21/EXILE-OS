//! Explicitly scoped device capabilities; resource reservation is not hardware permission.
use crate::e2::device_id::DeviceId;
use super::device_admission::DeviceAdmission;

const RESOURCE_RESERVED: u8 = 1 << 0;
const MMIO_RESERVED: u8 = 1 << 1;
const INTERRUPT_ROUTE: u8 = 1 << 2;
const DMA_ISOLATED: u8 = 1 << 3;

pub trait InterruptRouteEvidence {
    fn route_is_owned_by(&self, device: DeviceId, holder: u32) -> bool;
}

pub use super::dma_policy::DmaIsolationEvidence;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceCapabilities {
    device: DeviceId,
    holder: u32,
    bits: u8,
}

impl DeviceCapabilities {
    pub fn from_i1(admission: &DeviceAdmission) -> Self {
        let mut bits = RESOURCE_RESERVED;
        if admission.descriptor().kind().is_memory() {
            bits |= MMIO_RESERVED;
        }
        Self {
            device: admission.device(),
            holder: admission.holder().get(),
            bits,
        }
    }

    pub fn bind_interrupt_route<E: InterruptRouteEvidence>(&mut self, evidence: &E) -> bool {
        if evidence.route_is_owned_by(self.device, self.holder) {
            self.bits |= INTERRUPT_ROUTE;
            true
        } else {
            false
        }
    }

    pub fn bind_dma_isolation<E: DmaIsolationEvidence>(&mut self, evidence: &E) -> bool {
        if evidence.device_is_iommu_isolated(self.device) {
            self.bits |= DMA_ISOLATED;
            true
        } else {
            false
        }
    }

    pub const fn has_resource_reservation(&self) -> bool {
        self.bits & RESOURCE_RESERVED != 0
    }

    pub const fn has_mmio_reservation(&self) -> bool {
        self.bits & MMIO_RESERVED != 0
    }

    pub const fn has_interrupt_route(&self) -> bool {
        self.bits & INTERRUPT_ROUTE != 0
    }

    pub const fn has_dma_isolation(&self) -> bool {
        self.bits & DMA_ISOLATED != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        e2::device_id::{BusKind, DeviceId},
        i1::{
            generation::Generation,
            reservation::ReservationHandle,
            resource::ResourceDescriptor,
            resource_kind::ResourceKind,
            types::{HolderId, ResourceId},
        },
    };

    struct RouteEvidence {
        device: DeviceId,
        holder: u32,
    }

    impl InterruptRouteEvidence for RouteEvidence {
        fn route_is_owned_by(&self, device: DeviceId, holder: u32) -> bool {
            self.device == device && self.holder == holder
        }
    }

    struct DmaEvidence(DeviceId);

    impl DmaIsolationEvidence for DmaEvidence {
        fn device_is_iommu_isolated(&self, device: DeviceId) -> bool {
            self.0 == device
        }
    }

    fn admission() -> DeviceAdmission {
        let device = DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap();
        let holder = HolderId::new(9).unwrap();
        let descriptor = ResourceDescriptor::new(
            device,
            ResourceKind::Mmio64,
            0xfee0_0000,
            0x1000,
            false,
            Some(0),
            0x1000,
        )
        .unwrap();
        let handle = ReservationHandle {
            tag: 2,
            id: ResourceId {
                slot: 0,
                generation: Generation::FIRST,
            },
            device,
            holder,
        };
        DeviceAdmission::from_i1(handle, descriptor).unwrap()
    }

    #[test]
    fn reservation_does_not_imply_interrupt_or_dma_authority() {
        let mut capabilities = DeviceCapabilities::from_i1(&admission());
        assert!(capabilities.has_resource_reservation());
        assert!(capabilities.has_mmio_reservation());
        assert!(!capabilities.has_interrupt_route());
        assert!(!capabilities.has_dma_isolation());

        let proof = admission();
        let device = proof.device();
        let holder = proof.holder().get();
        assert!(!capabilities.bind_interrupt_route(&RouteEvidence {
            device,
            holder: holder + 1,
        }));
        assert!(!capabilities.has_interrupt_route());
        assert!(!capabilities.bind_dma_isolation(&DmaEvidence(
            DeviceId::new(BusKind::Pci, 0, 0x101, 1).unwrap(),
        )));
        assert!(!capabilities.has_dma_isolation());
    }

    #[test]
    fn interrupt_and_dma_bits_require_separate_positive_evidence() {
        let proof = admission();
        let device = proof.device();
        let holder = proof.holder().get();
        let mut capabilities = DeviceCapabilities::from_i1(&proof);
        assert!(capabilities.bind_interrupt_route(&RouteEvidence { device, holder }));
        assert!(capabilities.has_interrupt_route());
        assert!(capabilities.bind_dma_isolation(&DmaEvidence(device)));
        assert!(capabilities.has_dma_isolation());
    }
}
