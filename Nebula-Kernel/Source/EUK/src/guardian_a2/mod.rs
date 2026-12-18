//! GUARDIAN A2 — runtime trust enforcement and integrity monitoring.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A2 consumes the A1 boot-trust result and watches registered memory regions
//! at runtime: a bounded registry, an allocation-free measurement engine, a
//! per-region trust state machine, a deterministic enforcement policy, a
//! bounded event journal, and an explicit A1-to-A2 handoff.
//!
//! A2 is OPT-IN AND DORMANT. Nothing in `kernel.rs` declares or calls this
//! module, and a freshly created `Monitor` refuses to measure, baseline or
//! grant trust until it has been activated with a handoff grant derived from an
//! A1 `BootTrustSession`. See `docs/GUARDIAN_A2_ARCHITECTURE.md`.
//!
//! HONEST LIMITS: A2 has no hardware memory-protection integration, no
//! production physical-memory reader, no caller authentication, and an A1
//! that cannot yet reach `Verified` in production. See the architecture doc.
//!
//! Unused-code lint is silenced because the public API is intentionally not
//! consumed by the kernel yet (same convention as `guardian/mod.rs`).
#![allow(dead_code)]

pub mod audit;
pub mod baseline;
pub mod boundary;
pub mod enforcement;
pub mod error;
pub mod event;
pub mod handoff;
pub mod hash;
pub mod journal;
pub mod measurement;
pub mod monitor;
pub mod permissions;
pub mod policy;
pub mod region;
pub mod registry;
pub mod snapshot;
pub mod transitions;
pub mod trust_state;
pub mod types;

#[cfg(test)]
mod host_adapter;
#[cfg(test)]
mod tests;

pub use error::{A2Error, Result};
pub use handoff::{A1Evidence, Grant, GrantLevel, validate_evidence};
pub use monitor::{Monitor, Phase, Verdict};
pub use policy::EnforcementMode;
pub use trust_state::RegionTrust;
pub use types::{Generation, RegionId};
