//! Mission F building blocks for a bounded x86-64 VM root.
//!
//! This module is not part of the default boot path. Its opt-in high-half self-test
//! can install a shared U2 kernel template and activate an E3 root on the BSP only.
//!
//! Failure contract (see `OWNERSHIP_CONTRACT.md`): every VM transaction either
//! restores a verified pre-operation state or leaves the VM explicitly
//! `Poisoned`/`CleanupPending` with the obligations needed to finish, which
//! `PageTableVm::recover` completes idempotently. Invalidation is local-CPU only;
//! no SMP shootdown is implemented here.
pub mod boot_selftest;
pub mod fault_inject;
pub mod fault_sweep;
pub mod hardware;
pub mod hw_selftest;
pub mod inactive_tlb;
pub mod mapped_window;
pub mod root_policy;

// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use inactive_tlb::{DeferredTlb, DeferredTlbSnapshot, InactiveRootTlb};
// Public API re-export; unused while this layer is inert in the boot path.
#[allow(unused_imports)]
pub use root_policy::{RootLifecycle, RootPolicyError};

#[cfg(test)]
mod tests;
