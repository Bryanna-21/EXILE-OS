//! H5 bounded memory-pressure coordination over the existing H3 reclaimer.
//!
//! This module owns no physical frames, H2 handles, or reclamation engine.
//! It is compiled only with `--h5` / `cfg(euk_h5)` and is never boot-invoked.
pub mod audit;
pub mod config;
pub mod coordinator;
pub mod error;
pub mod lifecycle;
pub mod policy;
pub mod pressure;
pub mod rate_limit;
pub mod sample;
pub mod telemetry;
pub mod worker;

pub use config::H5Config;
pub use coordinator::{H5Coordinator, H5StepOutcome};
pub use error::H5Error;
pub use lifecycle::WorkerState;
pub use sample::PressureSample;
pub use telemetry::H5Telemetry;

#[cfg(any(test, euk_h5_test))]
pub mod tests;
