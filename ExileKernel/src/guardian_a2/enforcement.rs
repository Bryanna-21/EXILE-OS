//! Access decisions derived from trust state and policy mode.
//! SPDX-License-Identifier: Apache-2.0

use super::policy::EnforcementMode;
use super::trust_state::RegionTrust;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// The region may be relied upon.
    Allow,
    /// Reliance is tolerated only because the policy is audit-only; the caller
    /// must record that the region was not Trusted.
    AllowAudited,
    Deny,
}

/// Compromised, Revoked and Unregistered regions are denied in EVERY mode:
/// audit-only relaxes only the not-yet/no-longer-confirmed states.
pub const fn decide_access(state: RegionTrust, mode: EnforcementMode) -> Access {
    match (state, mode) {
        (RegionTrust::Trusted, _) => Access::Allow,
        (RegionTrust::Pending | RegionTrust::Degraded, EnforcementMode::AuditOnly) => {
            Access::AllowAudited
        }
        _ => Access::Deny,
    }
}
