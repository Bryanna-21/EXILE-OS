//! GUARDIAN A1 — boot trust foundation.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A1 decides, from evidence, whether a kernel image may be treated as trusted:
//! descriptor and bounds checks, digest comparison, signature verification under
//! a key that a trust anchor enrolled, bounded key and measurement storage, a
//! trust state machine, and a boot-handoff cross-check. Every step fails closed.
//!
//! It is INDEPENDENT of the boot path: nothing in the kernel declares or calls
//! this module. See `docs/A1_BOOT_TRUST.md` for the intended initialisation point.
//!
//! HONEST LIMITS (details in the docs): A1 ships SHA-256 but NO signature
//! implementation, so with the production verifier every image is rejected; no
//! Secure Boot integration exists; no trust anchor can be provisioned by today's
//! loaders; the measurement log is software-only.

pub mod boot_config;
pub mod boot_measurement;
pub mod digest;
pub mod error;
pub mod handoff;
pub mod image;
pub mod image_verify;
pub mod key_store;
pub mod policy;
pub mod public_key;
pub mod signature;
pub mod trust;
pub mod trust_anchor;

// Internal helpers: not part of the public A1 API.
mod integrity;
mod validation;

#[cfg(test)]
mod tests;

// The surface future GUARDIAN initialisation needs.
pub use boot_config::{BootSecurityConfig, RawBootConfig, RecoveryPolicy};
pub use boot_measurement::{MeasurementLog, MeasurementRecord};
pub use digest::{BuiltinDigest, DigestAlgorithm, DigestProvider};
pub use error::{BootTrustError, Result};
pub use handoff::{MultibootHandoff, validate_bootinfo_handoff, validate_multiboot_handoff};
pub use image::{ImageDescriptor, ImageFormat, ImageIdentity, ImageParams, VerificationMetadata};
pub use image_verify::{VerificationOutcome, VerificationReport, verify_image};
pub use key_store::KeyStore;
pub use policy::{BootDecision, BootTrustSession};
pub use signature::{FailClosedVerifier, SignatureAlgorithm, SignatureVerifier};
pub use trust::{TrustMachine, TrustState};
pub use trust_anchor::{TrustAnchor, TrustAnchorId, TrustAnchorRegistry};
