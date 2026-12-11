//! J2 binds J1 device-bound vector leases to the existing IRQ table lifecycle.
//! No allocator, controller programming, hardware activation, or second dispatch path.
pub mod audit;
pub mod binding;
pub mod error;
pub mod generation;
pub mod handle;
pub mod identity;
pub mod irq_adapter;
pub mod j1_adapter;
pub mod lifecycle;
pub mod policy;
pub mod recovery;
pub mod registration;
pub mod unregistration;
pub mod registry;
pub mod request;
pub mod statistics;
pub mod transaction;
pub mod types;
pub mod validation;
#[cfg(test)] pub mod mock;
#[cfg(test)] mod tests;
pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;
pub const USE_EXISTING_IRQ_DISPATCH: bool = true;
pub const MAX_VECTORS_PER_BINDING: usize = crate::j1::MAX_VECTORS_PER_REQUEST;
