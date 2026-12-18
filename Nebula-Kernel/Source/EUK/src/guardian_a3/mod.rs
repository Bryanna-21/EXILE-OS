//! GUARDIAN A3 — verified boot authorization bridge.
//! SPDX-License-Identifier: Apache-2.0
//!
//! This opt-in adapter binds A1's cryptographic verification result to the
//! existing Multiboot or UEFI handoff checks. It deliberately does not provide
//! a signature algorithm, key provisioning mechanism, or boot-entry activation.
//! The caller must supply image bytes and a descriptor from a trusted loader
//! integration. Restricted/measure-only decisions never produce authorization.

pub mod authorization;

#[cfg(test)]
mod tests;
