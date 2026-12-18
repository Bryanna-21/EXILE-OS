//! H3 controlled physical-memory reclamation over the existing H2 ownership layer.
//! H3 never frees frames directly: successful reclamation calls H2Memory::release.
pub mod accounting;
pub mod audit;
pub mod candidate;
pub mod config;
pub mod coordinator;
pub mod deferred;
pub mod diagnostics;
pub mod eligibility;
pub mod error;
pub mod executor;
pub mod generation;
pub mod owner_check;
pub mod pin_check;
pub mod planner;
pub mod policy;
pub mod pressure;
pub mod priority;
pub mod reclaim_queue;
pub mod record;
pub mod recovery;
pub mod reference_check;
pub mod registry;
pub mod reservation;
pub mod rollback;
pub mod state;
pub mod statistics;
pub mod transaction;

pub use config::H3Config;
pub use record::AllocationId;
pub use coordinator::{BatchOutcome, H3Pin, Reclaimer, ReclaimOutcome, RegistrationFailure};
pub use error::H3Error;
pub use priority::Priority;
pub use state::LifecycleState;

#[cfg(test)]
mod tests;
