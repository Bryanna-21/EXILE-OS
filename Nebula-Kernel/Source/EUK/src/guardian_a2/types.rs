//! Primitive strongly-typed values and capacity constants.
//! SPDX-License-Identifier: Apache-2.0

use super::error::{A2Error, Result};

/// Maximum number of registered regions. Registration beyond this fails.
pub const MAX_REGIONS: usize = 32;
/// Journal capacity in events.
pub const JOURNAL_CAPACITY: usize = 64;
/// Page size used for region alignment.
pub const PAGE_SIZE: u64 = 4096;
/// Largest region A2 accepts (256 MiB), matching A1's image bound.
pub const MAX_REGION_LEN: u64 = 256 * 1024 * 1024;
/// Length of every digest A2 handles (SHA-256).
pub const DIGEST_LEN: usize = 32;

/// Stable, nonzero region identifier. Zero is rejected so that it can never be
/// confused with "no region" in packed or zero-initialised data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegionId(u32);

impl RegionId {
    pub const fn new(raw: u32) -> Result<Self> {
        if raw == 0 {
            Err(A2Error::InvalidRegionId)
        } else {
            Ok(Self(raw))
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Monotonic generation counter attached to trust records and baselines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Generation(u64);

impl Generation {
    pub const ZERO: Generation = Generation(0);
    pub const MAX: Generation = Generation(u64::MAX);

    pub const fn get(self) -> u64 {
        self.0
    }

    /// Next generation, or `None` at the maximum (never wraps).
    pub const fn next(self) -> Option<Generation> {
        match self.0.checked_add(1) {
            Some(v) => Some(Generation(v)),
            None => None,
        }
    }
}

/// A SHA-256 sized value. Equality in security decisions must use `ct_eq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digest256(pub [u8; DIGEST_LEN]);

impl Digest256 {
    pub const ZERO: Digest256 = Digest256([0u8; DIGEST_LEN]);

    pub fn as_bytes(&self) -> &[u8; DIGEST_LEN] {
        &self.0
    }

    /// Constant-time comparison (delegates to the A1 primitive).
    pub fn ct_eq(&self, other: &Digest256) -> bool {
        crate::guardian::boot::digest::ct_eq_bytes(&self.0, &other.0)
    }
}
