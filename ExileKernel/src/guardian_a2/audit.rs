//! In-kernel invariant audit of a `Monitor`.
//! SPDX-License-Identifier: Apache-2.0
//!
//! `check` is read-only and allocation-free. It verifies the cross-module
//! invariants that no single module can enforce alone, and reports WHICH one
//! failed so a violation is diagnosable, never just "bad".

use super::handoff::GrantLevel;
use super::monitor::{Monitor, Phase};
use super::trust_state::RegionTrust;
use super::types::MAX_REGIONS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Invariant {
    RegistryTrustMismatch = 1,
    TrustedWithoutBaseline = 2,
    TrustedWhileDormant = 3,
    TrustedUnderRestrictedGrant = 4,
    CompromisedWithPendingUpdate = 5,
    JournalOrder = 6,
    WritableExecutableRegistered = 7,
    GrantPhaseMismatch = 8,
    DormantStateAdvanced = 9,
}

pub fn check(m: &Monitor) -> Result<(), Invariant> {
    let len = m.registry.len();
    for slot in 0..MAX_REGIONS {
        let state = m.trust.get(slot).map(|r| r.state());
        let registered = slot < len;
        match (registered, state) {
            (true, Some(RegionTrust::Unregistered)) | (true, None) => {
                return Err(Invariant::RegistryTrustMismatch);
            }
            (false, Some(s)) if s != RegionTrust::Unregistered => {
                return Err(Invariant::RegistryTrustMismatch);
            }
            (false, _) if m.baselines.get(slot).is_some() => {
                return Err(Invariant::RegistryTrustMismatch);
            }
            _ => {}
        }
        let (Some(state), true) = (state, registered) else {
            continue;
        };
        let baseline = m.baselines.get(slot);
        if m.phase == Phase::Dormant
            && matches!(
                state,
                RegionTrust::Trusted | RegionTrust::Degraded | RegionTrust::Compromised
            )
        {
            return Err(if state == RegionTrust::Trusted {
                Invariant::TrustedWhileDormant
            } else {
                Invariant::DormantStateAdvanced
            });
        }
        if matches!(state, RegionTrust::Trusted | RegionTrust::Degraded) && baseline.is_none() {
            return Err(Invariant::TrustedWithoutBaseline);
        }
        if state == RegionTrust::Compromised && baseline.is_some_and(|b| b.pending().is_some()) {
            return Err(Invariant::CompromisedWithPendingUpdate);
        }
        if state == RegionTrust::Trusted
            && matches!(m.grant, Some(g) if g.level() == GrantLevel::Restricted)
        {
            return Err(Invariant::TrustedUnderRestrictedGrant);
        }
    }
    for spec in m.registry.iter() {
        if spec.permissions().writable() && spec.permissions().executable() {
            return Err(Invariant::WritableExecutableRegistered);
        }
    }
    if (m.phase == Phase::Active) != m.grant.is_some() {
        return Err(Invariant::GrantPhaseMismatch);
    }
    let mut prev: Option<u64> = None;
    for e in m.journal.iter() {
        if let Some(p) = prev
            && e.seq() <= p
        {
            return Err(Invariant::JournalOrder);
        }
        if e.seq() >= m.journal.next_seq() {
            return Err(Invariant::JournalOrder);
        }
        prev = Some(e.seq());
    }
    Ok(())
}
