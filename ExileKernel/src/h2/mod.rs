//! H2 physical-memory ownership layer. H1 remains the sole physical frame allocator.
pub mod audit;
pub mod constraints;
pub mod diagnostics;
pub mod error;
pub mod handle;
pub mod fragmentation;
pub mod lifecycle;
pub mod metadata;
pub mod metadata_audit;
pub mod owner;
pub mod page_table;
pub mod ownership;
pub mod pin;
pub mod process;
pub mod provider;
pub mod refcount;
pub mod reservation;
pub mod rollback;
pub mod stats;
pub mod transaction;
#[cfg(test)] mod tests;
#[cfg(test)] mod tests_extra;

pub use constraints::AllocationConstraints;
pub use error::H2Error;
pub use handle::H2FrameHandle;
pub use owner::FrameOwner;
pub use ownership::{H2Memory, H2OwnershipSnapshot};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use pin::PinGuard;
