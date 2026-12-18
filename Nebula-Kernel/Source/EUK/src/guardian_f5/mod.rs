#![allow(dead_code)]
pub mod error;
pub mod gate;
#[cfg(test)]
mod tests;
pub use error::{Error, Result};
pub use gate::{AuthorizationBackend, IntegrationCoordinator};
