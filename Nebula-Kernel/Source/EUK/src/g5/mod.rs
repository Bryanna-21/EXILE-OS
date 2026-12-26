//! EUK G5 security boundary primitives. SPDX-License-Identifier: Apache-2.0
//!
//! G5 deliberately reuses D5's process/address-space/user-return machinery and B3/D6's
//! capability, handle and IPC implementations. This module adds a versioned ABI policy,
//! owner-bound authorization adapters, bounded user-copy helpers, syscall gating and audit.
//! It does not install SYSCALL MSRs, load a GDT/TSS, or claim a hardware transition is active.
#![allow(dead_code)]

pub mod abi;
pub mod access_control;
pub mod arguments;
pub mod audit;
pub mod capability_owner;
pub mod capability_transfer;
pub mod copy_user;
pub mod d5_owner;
// Needs the D6 subsystem, which only `--d6`/`--k3` images compile.
#[cfg(euk_d6)]
pub mod d6_ipc;
pub mod dispatch;
pub mod entry;
pub mod errors;
pub mod handle_access;
pub mod handlers;
pub mod integration;
pub mod ipc_policy;
pub mod numbers;
pub mod owner_context;
pub mod policy;
pub mod process_identity;
pub mod process_policy_table;
pub mod return_path;
pub mod return_validation;
pub mod security_context;
pub mod selftest;
pub mod service;
pub mod syscall_frame;
pub mod syscall_registry;
pub mod user_range;
pub mod user_string;
