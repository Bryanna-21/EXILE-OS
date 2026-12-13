//! Explicitly scoped device capabilities; resource reservation is not hardware permission.
use crate::e2::device_id::DeviceId;
use super::device_admission::DeviceAdmission;

const RESOURCE_RESERVED: u8 = 1 << 0;
const MMIO_RESERVED: u8 = 1 << 1;
const INTERRUPT_ROUTE: u8 = 1 << 2;
const DMA_ISOLATED: u8 = 1 << 3;

pub trait InterruptRouteEvidence { fn route_is_owned_by(&self, device: DeviceId, holder: u32) -> bool; }
pub trait DmaIsolationEvidence { fn device_is_iommu_isolated(&self, device: DeviceId) -> bool; }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceCapabilities { device: DeviceId, holder: u32, bits: u8 }
impl DeviceCapabilities {
    pub fn from_i1(admission: &DeviceAdmission) -> Self {
        let mut bits = RESOURCE_RESERVED;
        if admission.descriptor().kind().is_memory() { bits |= MMIO_RESERVED; }
        Self { device: admission.device(), holder: admission.holder().get(), bits }
    }
    pub fn bind_interrupt_route<E: InterruptRouteEvidence>(&mut self, evidence: &E) -> bool {
        if evidence.route_is_owned_by(self.device, self.holder) { self.bits |= INTERRUPT_ROUTE; true } else { false }
    }
    pub fn bind_dma_isolation<E: DmaIsolationEvidence>(&mut self, evidence: &E) -> bool {
        if evidence.device_is_iommu_isolated(self.device) { self.bits |= DMA_ISOLATED; true } else { false }
    }
    pub const fn has_resource_reservation(&self) -> bool { self.bits & RESOURCE_RESERVED != 0 }
    pub const fn has_mmio_reservation(&self) -> bool { self.bits & MMIO_RESERVED != 0 }
    pub const fn has_interrupt_route(&self) -> bool { self.bits & INTERRUPT_ROUTE != 0 }
    pub const fn has_dma_isolation(&self) -> bool { self.bits & DMA_ISOLATED != 0 }
}
