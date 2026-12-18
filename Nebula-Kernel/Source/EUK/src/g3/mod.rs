//! G3: bounded PCI capability discovery and non-activating driver binding.
//! This module is opt-in. It never writes PCI configuration space or starts a device.
pub mod error;
pub mod bdf;
pub mod config;
pub mod capability;
pub mod msi;
pub mod msix;
pub mod interrupt;
pub mod driver;
pub mod matching;
pub mod registry;
pub mod binding;
pub mod resource;
pub mod device;
pub mod lifecycle;
pub mod rollback;
pub mod policy;
pub mod scan;
#[cfg(test)] pub mod mock;
#[cfg(test)] mod tests;
pub use error::{Error, Result};
