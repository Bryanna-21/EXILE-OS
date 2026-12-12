//! The complete region trust transition table and its application.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Compromised is a one-way street: its only exit is Revoked. No code path
//! restores a Compromised or Revoked region to Trusted.

use super::error::{A2Error, Result};
use super::trust_state::{Reason, RegionTrust, TrustRecord};

pub const fn is_legal(from: RegionTrust, to: RegionTrust) -> bool {
    matches!(
        (from, to),
        (RegionTrust::Unregistered, RegionTrust::Pending)
            | (RegionTrust::Pending, RegionTrust::Trusted)
            | (RegionTrust::Pending, RegionTrust::Degraded)
            | (RegionTrust::Pending, RegionTrust::Compromised)
            | (RegionTrust::Pending, RegionTrust::Revoked)
            | (RegionTrust::Trusted, RegionTrust::Degraded)
            | (RegionTrust::Trusted, RegionTrust::Compromised)
            | (RegionTrust::Trusted, RegionTrust::Revoked)
            | (RegionTrust::Degraded, RegionTrust::Trusted)
            | (RegionTrust::Degraded, RegionTrust::Compromised)
            | (RegionTrust::Degraded, RegionTrust::Revoked)
            | (RegionTrust::Compromised, RegionTrust::Revoked)
    )
}

/// Applies a transition. The generation increases on every change; at the
/// (unreachable in practice) maximum, only moves INTO Compromised or Revoked
/// are still allowed, with a saturated generation, so integrity failures can
/// always be recorded while no further trust can ever be granted.
pub fn apply(record: &mut TrustRecord, to: RegionTrust, reason: Reason) -> Result<()> {
    if !is_legal(record.state, to) {
        return Err(A2Error::IllegalTransition);
    }
    match record.generation.next() {
        Some(g) => record.generation = g,
        None => {
            if !matches!(to, RegionTrust::Compromised | RegionTrust::Revoked) {
                return Err(A2Error::GenerationExhausted);
            }
        }
    }
    record.state = to;
    record.reason = Some(reason);
    Ok(())
}
