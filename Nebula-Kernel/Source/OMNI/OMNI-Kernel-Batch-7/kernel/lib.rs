//! OMNI-Kernel Batch 7: kernel-side scheduler, context switch, syscall entry logic and
//! user-address validation, written as a `no_std` library for Nebula's staged
//! OMNI Batch 8 x86-64 ring3 compatibility profile.
//!
//! WHAT RUNS WHERE (see docs/ARCHITECTURE.md for the full table):
//!  * `context` + `sched`: real code. The scheduler and context logic are linked into
//!    Batch 8's ring3 compatibility image and exercised by QEMU. Hosted tests also
//!    exercise the context-switch machinery on real stacks.
//!  * `syscall` + `uaccess`: real dispatch and user-address logic. Batch 8's QEMU
//!    ring3 test exercises CPL3 syscalls through the Batch 8 entry and this dispatch layer.
//!  * `msr`: real code; Batch 8 uses it to configure per-CPU syscall MSRs and GS bases.
//!  * `arch/x86_64/syscall_entry.S`: the Batch 7-specific entry stub is assembled and
//!    byte-checked but not linked; Batch 8 provides its own entry in `arch/x86_64/isr.S`.
//!
//! The Rust library is linked into the Batch 8 ring3 compatibility image. The separate
//! Batch 7 `syscall_entry.S` object remains unlinked; the canonical `nebula-runtime`
//! profile uses Nebula Core/Scheduler and Batch 11 lifecycle adapters.

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
// `is_multiple_of` needs Rust 1.90; this crate keeps an MSRV of 1.88.
#![allow(clippy::manual_is_multiple_of)]

#[cfg(test)]
extern crate std;

pub mod context;
pub mod msr;
pub mod sched;
pub mod status;
pub mod sync;
pub mod syscall;
pub mod uaccess;

#[cfg(test)]
mod tests;
