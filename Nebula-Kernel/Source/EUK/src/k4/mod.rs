//! K4 device/driver boundary composition over I1, G2 and J4.
//! This is an opt-in hardware boundary. Admitted BAR MMIO maps through the existing E3
//! page-table backend; IRQ programming, bus mastering, driver startup and IOMMU isolation
//! remain explicitly unavailable.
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

#[cfg(euk_k4_smp)]
pub mod cpu_lifecycle;
#[cfg(euk_k4_smp)]
pub mod cpu_offline;
#[cfg(euk_k4_smp)]
pub mod cross_cpu_teardown;
#[cfg(euk_k4_smp)]
pub mod ipi_coordinator;
#[cfg(euk_k4_smp)]
pub mod irq_synchronization;
#[cfg(euk_k4_smp)]
pub mod per_cpu_scheduler;
#[cfg(euk_k4_smp)]
pub mod process_scheduler;
#[cfg(euk_k4_smp)]
pub mod tlb_shootdown_runtime;
