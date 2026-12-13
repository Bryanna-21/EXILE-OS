//! D5 user-fault classification facade. Kernel-origin faults remain fatal.
pub use crate::usermode::{classify_user_fault, FaultAction, FaultReason};
