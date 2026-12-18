//! Return-to-user validation facade. Every return must pass D5's frame checks.
pub use crate::g5::return_validation::validate;
pub use crate::usermode::{validate_return_frame, UserError};
