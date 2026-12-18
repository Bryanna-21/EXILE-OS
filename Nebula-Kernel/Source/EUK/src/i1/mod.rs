//! EUK Mission I1: device resource management over the G-series PCI foundations.
//!
//! Dormant and opt-in (`--i1`). Nothing in the boot path calls into this module. A
//! reservation records a validated device-address-space range and nothing else: it does not
//! permit config writes, MMIO mapping, port I/O, bus mastering, MSI programming, DMA or driver
//! start (`g3::policy` keeps all of those denied). Physical frames remain H1/H2/H3's business.
pub mod address_range;
pub mod audit;
pub mod bar;
pub mod bar_decoder;
pub mod device;
pub mod error;
pub mod generation;
pub mod ownership;
pub mod pci_adapter;
pub mod recovery;
pub mod registry;
pub mod release;
pub mod reservation;
pub mod resource;
pub mod resource_kind;
pub mod resource_table;
pub mod statistics;
pub mod types;
pub mod validation;

#[cfg(test)]
mod tests;

/// I1 never activates hardware; reservations carry no hardware permission.
pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;
