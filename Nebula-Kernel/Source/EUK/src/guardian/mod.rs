//! GUARDIAN — EXILE-OS security subsystem, root module.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Only Phase A / milestone A1 (boot trust foundation) exists. No other
//! GUARDIAN engine is declared here, and nothing in `kernel.rs` declares this
//! module or calls into it: GUARDIAN is NOT active at boot.
//!
//! Unused-code lint is silenced because the public API is intentionally not
//! consumed by the kernel yet (same convention as `boot_foundation.rs`).
#![allow(dead_code)]

pub mod boot;
