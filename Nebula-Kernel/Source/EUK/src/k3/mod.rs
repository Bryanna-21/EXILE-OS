//! K3 integration surface over the existing D5/G4/B3/D6/G5 implementations.
//!
//! This module is compile-time opt-in. It deliberately adds no second process table,
//! page-table owner, syscall dispatcher, capability database, or IPC implementation.
//! The existing subsystems remain authoritative. Hardware activation remains blocked
//! until the kernel upper-half mapping and K2 runtime prerequisites are accepted.
#![allow(dead_code)]

pub mod address_space_owner;
pub mod address_space_registry;
pub mod capability_binding;
pub mod cr3_switch;
pub mod ipc_runtime;
pub mod process_manager;
pub mod process_reaper;
pub mod return_validation;
pub mod syscall_boundary;
pub mod user_entry;
pub mod user_fault;
pub mod usercopy;

pub const RUNTIME_ACTIVATION_BLOCKED: bool = true;
pub const REQUIRES_KERNEL_UPPER_HALF: bool = true;
pub const REQUIRES_K2_MEMORY_TRAP_SCHEDULER: bool = true;

#[cfg(euk_k3_runtime)]
pub mod runtime;
