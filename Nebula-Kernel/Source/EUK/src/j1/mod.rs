//! J1: bounded device-bound interrupt-vector reservations over G3 and I1.
//! Metadata-only: no controller programming, handler installation, or hardware activation.
pub mod audit;
pub mod error;
pub mod g3_adapter;
pub mod generation;
pub mod handle;
pub mod i1_adapter;
pub mod identity;
pub mod lifecycle;
pub mod planner;
pub mod policy;
pub mod record;
pub mod recovery;
pub mod registry;
pub mod release;
pub mod request;
pub mod snapshot;
pub mod statistics;
#[cfg(test)]
mod tests;
pub mod transaction;
pub mod vector_set;
pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;
pub const MAX_VECTORS_PER_REQUEST: usize = 32;
