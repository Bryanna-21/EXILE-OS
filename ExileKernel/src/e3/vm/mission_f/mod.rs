//! Mission F building blocks for a bounded, inactive x86-64 VM root.
//!
//! This module is intentionally not wired into boot. It never activates a root.
pub mod boot_selftest;
pub mod hardware;
pub mod inactive_tlb;
pub mod mapped_window;
pub mod root_policy;

pub use inactive_tlb::{DeferredTlb, DeferredTlbSnapshot};
pub use root_policy::{RootLifecycle, RootPolicyError};
