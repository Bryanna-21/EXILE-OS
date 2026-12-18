//! OMNI-Kernel Batch 11 (experimental, `no_std`): capabilities, IPC and service lifecycle policy.
//!
//! Before this batch the Rust kernel (Batches 7 to 10) had no capabilities and no IPC; they existed
//! only as Zig models (Batches 2 to 5). This crate implements a conformant SUBSET in Rust:
//!  * `caps` per-space handle tables with rights checks and generation-safe handles;
//!  * `ipc` channel endpoints, bounded queues, cancellation, deadlines and capability transfer;
//!  * `service` a capability-backed directory and connection broker;
//!  * `supervisor` bounded manifest validation, dependency ordering, health deadlines, restart
//!    backoff and reverse-dependency graceful shutdown policy.
//!
//! The supervisor module is a policy engine, not a process spawner. Its returned actions must be
//! executed by the native init runtime through the real process, scheduler and IPC interfaces.
//! Hosted state-machine tests do not claim ring-3 supervision or hardware acceptance.

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(clippy::manual_is_multiple_of)]

#[cfg(test)]
extern crate std;

pub mod caps;
pub mod ipc;
pub mod service;
pub mod status;
pub mod supervisor;
pub mod sys;
