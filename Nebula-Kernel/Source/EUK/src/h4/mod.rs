//! H4 production teardown orchestration. Compiled only with the explicit euk_h4 cfg;
//! never invoked by the default kernel boot path.
pub mod audit;
pub mod d5_adapter;
pub mod diagnostics;
pub mod e3_adapter;
pub mod error;
pub mod generation;
pub mod handoff;
pub mod lifecycle;
pub mod owner;
pub mod recovery;
pub mod registry;
pub mod resource;
pub mod statistics;
pub mod teardown;
pub mod transaction;
pub mod types;
pub mod validation;

pub use error::H4Error;
pub use teardown::{H4BuildFailure, H4Session};
#[cfg(any(test, euk_h4_test))]
pub mod tests;
