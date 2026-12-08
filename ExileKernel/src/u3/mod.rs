//! Mission U3: guarded kernel stacks in the live kernel address space.
//! SPDX-License-Identifier: Apache-2.0
//!
//! `kstack::StackPool` has always reserved a guard page below every stack but could not make it
//! inaccessible ("no page-table manager exists yet"). U2 built the kernel page tables and
//! reserved the kernel-stack area (PML4 slot 286) but maps nothing in it. U3 is the missing
//! layer: it maps real, H2-owned stack memory into that area with a genuinely unmapped guard
//! page below every stack, and unmaps and releases it again with TLB invalidation.
//!
//! Reuse (nothing is re-implemented):
//!   * `kstack::StackPool`        slot accounting, per-slot generations, guard/stack geometry
//!   * `h2::H2Memory`             ownership of every stack frame (owner `Kernel`); H1 stays the
//!                                only allocator underneath
//!   * `u2::boot_adapter::KernelFrames`, `u2::table_allocator`, `u2::mapping_transaction`,
//!     `u2::mapping_apply::map_page`, `u2::table_walk`   page-table frames, journalled writes,
//!                                rollback and verification
//!   * `e3::vm::tlb::TlbInvalidator`   local `invlpg` (single CPU only; no shootdown is claimed)
//!
//! Public surface: `StackVm`, `VmStack`, `Geometry`, `Error`. Page-table helpers are private.
//! Page-table frames are never freed back to H2 while the address space lives (at most one PD
//! and one PT, because the whole stack window fits one 2 MiB page-table span); they are reused.
#![allow(dead_code)]

pub mod geometry;
mod pt;
pub mod stack_vm;
#[cfg(not(test))]
pub mod hw;
#[cfg(test)]
mod tests;

pub use geometry::Geometry;
pub use stack_vm::{StackVm, VmStack};

use crate::h2::H2Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Stack size or slot count outside the supported window.
    Geometry,
    /// Every slot is in use (or retired).
    Exhausted,
    /// The unique StackVm instance identifier space is exhausted.
    InstanceExhausted,
    /// The handle was already destroyed or never active.
    StaleHandle,
    /// The handle belongs to another `StackVm`.
    ForeignHandle,
    /// Backing frames could not be obtained or returned (H2/H1).
    Memory(H2Error),
    /// A page-table operation failed; rollback may have failed and resources may be quarantined.
    Map(crate::u2::Error),
    /// Local TLB invalidation failed.
    Tlb,
    /// Post-condition check of the live tables failed.
    Verify,
    /// The stack is unmapped but its frames are still held; `reclaim` must be retried.
    PendingReclaim,
}

impl From<crate::u2::Error> for Error {
    fn from(e: crate::u2::Error) -> Self {
        Error::Map(e)
    }
}
impl From<H2Error> for Error {
    fn from(e: H2Error) -> Self {
        Error::Memory(e)
    }
}
