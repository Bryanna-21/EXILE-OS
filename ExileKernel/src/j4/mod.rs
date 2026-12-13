//! J4 is a bounded, caller-driven routing preparation layer. It never programs hardware.
pub mod accounting;
pub mod audit;
pub mod capabilities;
pub mod controller;
pub mod controller_kind;
pub mod controller_registry;
pub mod controller_registry_ops;
pub mod destination;
pub mod diagnostics;
pub mod errors;
pub mod generation;
pub mod hardware;
pub mod identity;
#[cfg(all(not(test), not(j4_standalone)))]
pub mod j1_adapter;
#[cfg(all(not(test), not(j4_standalone)))]
pub mod j2_adapter;
#[cfg(all(not(test), not(j4_standalone)))]
pub mod j3_adapter;
pub mod ownership;
pub mod polarity;
pub mod registry;
pub mod route;
pub mod route_registry;
pub mod routing_policy;
pub mod routing_validation;
pub mod source;
pub mod source_kind;
pub mod source_registry;
pub mod source_registry_ops;
pub mod stats;
#[cfg(test)]
mod tests;
pub mod transaction;
pub mod transaction_abort;
pub mod transaction_commit;
pub mod transaction_state;
pub mod trigger;
// J5 is a nested opt-in extension of J4; it remains absent from default builds.
#[cfg(euk_j5)]
#[path = "../j5/mod.rs"]
pub mod j5;
#[cfg(euk_j5)]
pub mod firmware_bridge;
pub const HARDWARE_OPERATIONS_SUPPORTED: bool = false;
pub const MAX_REGISTRY_CAPACITY: usize = 256;
