//! H2 physical-memory ownership layer. H1 remains the sole physical frame allocator.
pub mod audit;
pub mod constraints;
pub mod diagnostics;
pub mod error;
pub mod fragmentation;
pub mod handle;
pub mod lifecycle;
#[path = "../../../../Core/Memory/src/contract.rs"]
pub mod nebula_memory_contract;
pub mod nebula_adapter;
pub mod metadata;
pub mod metadata_audit;
pub mod owner;
pub mod ownership;
pub mod page_table;
pub mod pin;
pub mod process;
pub mod provider;
pub mod refcount;
pub mod reservation;
pub mod rollback;
pub mod stats;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_extra;
pub mod transaction;

pub use constraints::AllocationConstraints;
pub use error::H2Error;
pub use handle::H2FrameHandle;
pub use owner::FrameOwner;
pub use ownership::{H2Memory, H2OwnershipSnapshot};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use pin::PinGuard;
