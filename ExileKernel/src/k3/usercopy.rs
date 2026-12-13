//! Bounded user-copy helpers backed by G5 range and memory-permission checks.
pub use crate::g5::copy_user::{copy_from_user, copy_to_user, CopyError};
