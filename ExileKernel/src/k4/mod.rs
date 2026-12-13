//! K4 device/driver boundary composition over I1, G2 and J4.
//! This is an opt-in policy layer. It does not map MMIO, program interrupt hardware,
//! enable bus mastering, start drivers, or claim IOMMU isolation.
pub mod device_admission;
pub mod device_capabilities;
pub mod dma_policy;
pub mod driver_fault;
pub mod driver_lifecycle;
pub mod mmio_ownership;

pub const K4_DEVICE_HARDWARE_READY: bool = false;
pub const K4_DMA_ISOLATION_ENFORCED: bool = false;
pub const K4_DRIVER_SERVICE_ISOLATION_READY: bool = false;
pub const REQUIRES_K3_USER_SERVICE_RUNTIME: bool = true;
