//! K4 reuses the existing acknowledged cross-CPU shootdown implementation.
pub use crate::smp::shootdown;
pub const REMOTE_TLB_SHOOTDOWN_HARDWARE_READY: bool = false;
