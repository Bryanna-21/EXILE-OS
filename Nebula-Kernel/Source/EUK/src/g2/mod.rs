//! EUK Mission G2: bounded PCI resource ownership and DMA preparation.
//!
//! This module is compiled only by the explicit `--g2` build. It does not run
//! during ordinary boot, enable PCI decode, enable bus mastering, or start drivers.
pub mod activation;
pub mod bar;
pub mod bar_probe;
pub mod dma;
pub mod mmio;
pub mod registry;
pub mod resource;
pub mod vtd;
pub mod vtd_invalidation;
pub mod vtd_tables;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

pub use activation::{ActivationError, ActivationState, DeviceActivation};
pub use bar::{BarError, BarResource, decode_sized_bar, inspect_function, validate_sized_resource};
pub use registry::{ResourceLease, ResourceManager};
pub use resource::{AddressSpace, ResourceOwner, ResourceRange};
