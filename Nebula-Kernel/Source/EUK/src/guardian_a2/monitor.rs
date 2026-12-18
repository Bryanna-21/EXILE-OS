//! The runtime integrity monitor: registry + baselines + per-region trust +
//! policy + journal, behind one activation gate.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Failure rules (requirement H):
//!   * State is truth, the journal is evidence. A state change is applied
//!     BEFORE it is journaled, so a full journal can never hide a violation.
//!   * If a Critical event cannot be journaled the operation returns
//!     `Err(JournalFull)` (observable) and the sticky `journal_fault` flag is
//!     set; in Enforce mode a journal fault denies all access.
//!   * No operation turns a failed or unavailable measurement into a match.
//!   * Nothing here ever moves Compromised/Revoked back to Trusted.

use super::baseline::{Baseline, BaselineStore, Match, UpdateTicket};
use super::enforcement::{Access, decide_access};
use super::error::{A2Error, Result};
use super::event::{EventKind, Severity};
use super::handoff::{Grant, GrantLevel};
use super::journal::Journal;
use super::measurement::{MemoryView, measure};
use super::permissions::{Permissions, raw_is_wx};
use super::policy::{EnforcementMode, Policy, Violation};
use super::region::{Lifecycle, RegionSpec};
use super::registry::Registry;
use super::transitions::apply;
use super::trust_state::{Reason, RegionTrust, TrustRecord};
use super::types::{Generation, MAX_REGIONS, RegionId};

/// First 8 bytes of a 32-byte value, big-endian (journal detail field).
fn prefix_u64(v: &[u8; 32]) -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = *v;
    u64::from_be_bytes([a, b, c, d, e, f, g, h])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    /// Registration and configuration only. No trust can be granted.
    Dormant = 1,
    Active = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Matched,
    /// An authorised staged baseline update was committed.
    UpdateCommitted,
    Degraded,
    Compromised {
        escalate: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Summary {
    pub matched: u32,
    pub updated: u32,
    pub degraded: u32,
    pub compromised: u32,
    pub skipped: u32,
    /// First error hit while sweeping, if any. The sweep still visits every
    /// region; a non-`None` value means it must NOT be treated as clean.
    pub first_error: Option<A2Error>,
}

impl Summary {
    pub const fn is_clean(&self) -> bool {
        self.first_error.is_none() && self.compromised == 0 && self.degraded == 0
    }
}

#[derive(Debug)]
pub struct Monitor {
    pub(super) phase: Phase,
    pub(super) registry: Registry,
    pub(super) baselines: BaselineStore,
    pub(super) trust: [TrustRecord; MAX_REGIONS],
    pub(super) journal: Journal,
    pub(super) policy: Policy,
    pub(super) grant: Option<Grant>,
    pub(super) journal_fault: bool,
}

impl Monitor {
    pub const fn new(mode: EnforcementMode) -> Self {
        Self {
            phase: Phase::Dormant,
            registry: Registry::new(),
            baselines: BaselineStore::new(),
            trust: [TrustRecord::new(); MAX_REGIONS],
            journal: Journal::new(),
            policy: Policy::new(mode),
            grant: None,
            journal_fault: false,
        }
    }

    // ---- inspection ----

    pub const fn phase(&self) -> Phase {
        self.phase
    }

    pub const fn registry(&self) -> &Registry {
        &self.registry
    }

    pub const fn journal(&self) -> &Journal {
        &self.journal
    }

    pub const fn policy(&self) -> &Policy {
        &self.policy
    }

    pub const fn grant(&self) -> Option<&Grant> {
        self.grant.as_ref()
    }

    pub const fn journal_fault(&self) -> bool {
        self.journal_fault
    }

    pub fn record_of(&self, id: RegionId) -> Option<&TrustRecord> {
        self.registry.slot_of(id).and_then(|s| self.trust.get(s))
    }

    pub fn trust_of(&self, id: RegionId) -> Option<RegionTrust> {
        self.record_of(id).map(|r| r.state())
    }

    pub fn baseline_of(&self, id: RegionId) -> Option<&Baseline> {
        self.registry
            .slot_of(id)
            .and_then(|s| self.baselines.get(s))
    }

    pub fn journal_mut_acknowledge(&mut self, through: u64) -> Result<()> {
        self.journal.acknowledge_through(through)
    }

    // ---- internals ----

    fn require_active(&self) -> Result<()> {
        if self.phase == Phase::Active {
            Ok(())
        } else {
            Err(A2Error::NotActivated)
        }
    }

    fn locate(&self, id: RegionId) -> Result<(usize, RegionSpec)> {
        let slot = self.registry.slot_of(id).ok_or(A2Error::RegionNotFound)?;
        let spec = *self
            .registry
            .get_slot(slot)
            .ok_or(A2Error::RegionNotFound)?;
        Ok((slot, spec))
    }

    fn state_at(&self, slot: usize) -> Result<RegionTrust> {
        self.trust
            .get(slot)
            .map(|r| r.state())
            .ok_or(A2Error::RegionNotFound)
    }

    fn gen_at(&self, slot: usize) -> Generation {
        self.trust
            .get(slot)
            .map(|r| r.generation())
            .unwrap_or(Generation::ZERO)
    }

    /// Journals an event. Non-critical failures are swallowed (counted in the
    /// journal's `refused`); Critical failures set the fault flag and error.
    fn log(
        &mut self,
        kind: EventKind,
        id: Option<RegionId>,
        rgen: Generation,
        detail: u64,
    ) -> Result<()> {
        match self.journal.append(kind, id, rgen, detail) {
            Ok(_) => Ok(()),
            Err(e) => {
                if kind.severity() == Severity::Critical {
                    self.journal_fault = true;
                    Err(e)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn set_state(
        &mut self,
        slot: usize,
        id: RegionId,
        to: RegionTrust,
        reason: Reason,
    ) -> Result<()> {
        let from = self.state_at(slot)?;
        let rec = self.trust.get_mut(slot).ok_or(A2Error::RegionNotFound)?;
        apply(rec, to, reason)?;
        let rgen = rec.generation();
        let detail =
            (u64::from(from.id()) << 16) | (u64::from(to.id()) << 8) | u64::from(reason.id());
        let kind = if to == RegionTrust::Revoked {
            EventKind::RegionRevoked
        } else {
            EventKind::StateChanged
        };
        self.log(kind, Some(id), rgen, detail)
    }

    fn ceiling_blocks_trust(&self) -> bool {
        matches!(self.grant, Some(g) if g.level() == GrantLevel::Restricted)
    }

    fn not_ready(state: RegionTrust) -> A2Error {
        match state {
            RegionTrust::Compromised => A2Error::RegionCompromised,
            RegionTrust::Revoked => A2Error::RegionRevoked,
            _ => A2Error::RegionNotReady,
        }
    }

    // ---- lifecycle ----

    /// Registers a region (Dormant only; the registry is sealed on activation).
    pub fn register(&mut self, spec: RegionSpec) -> Result<()> {
        let slot = self.registry.register(spec)?;
        let id = spec.id();
        let rec = self.trust.get_mut(slot).ok_or(A2Error::RegistryFull)?;
        apply(rec, RegionTrust::Pending, Reason::Registered)?;
        let rgen = rec.generation();
        self.log(
            EventKind::RegionRegistered,
            Some(id),
            rgen,
            u64::from(spec.kind().id()),
        )
    }

    /// Activates the monitor from a validated A1 grant. One-way, once.
    pub fn activate(&mut self, grant: Grant) -> Result<()> {
        if self.phase == Phase::Active {
            return Err(A2Error::AlreadyActivated);
        }
        self.registry.seal();
        let head = prefix_u64(grant.chain_head());
        self.grant = Some(grant);
        self.phase = Phase::Active;
        self.log(EventKind::Activated, None, Generation::ZERO, head)
    }

    // ---- baselines ----

    pub fn establish_baseline(&mut self, id: RegionId, view: &dyn MemoryView) -> Result<()> {
        self.require_active()?;
        let (slot, spec) = self.locate(id)?;
        let state = self.state_at(slot)?;
        if state != RegionTrust::Pending {
            return Err(Self::not_ready(state));
        }
        let m = match measure(&spec, view) {
            Ok(m) => m,
            Err(e) => {
                let rgen = self.gen_at(slot);
                self.log(
                    EventKind::MeasurementUnavailable,
                    Some(id),
                    rgen,
                    u64::from(e.code()),
                )?;
                return Err(e);
            }
        };
        self.baselines.establish(slot, m.binding)?;
        let (to, reason) = if self.ceiling_blocks_trust() {
            (RegionTrust::Degraded, Reason::TrustCeiling)
        } else {
            (RegionTrust::Trusted, Reason::BaselineEstablished)
        };
        self.set_state(slot, id, to, reason)?;
        let rgen = self.gen_at(slot);
        self.log(EventKind::BaselineEstablished, Some(id), rgen, 0)
    }

    /// Stages an authorised baseline update (compare-and-swap). Memory must
    /// later measure to exactly `ticket.next` for the update to commit.
    pub fn authorize_update(&mut self, ticket: UpdateTicket) -> Result<()> {
        self.require_active()?;
        let (slot, spec) = self.locate(ticket.id)?;
        let state = self.state_at(slot)?;
        let rgen = self.gen_at(slot);
        let outcome = if spec.lifecycle() != Lifecycle::Updatable {
            Err(A2Error::UpdateNotPermitted)
        } else if state != RegionTrust::Trusted {
            Err(Self::not_ready(state))
        } else {
            self.baselines.stage(slot, &ticket)
        };
        match outcome {
            Ok(()) => self.log(EventKind::BaselineStaged, Some(ticket.id), rgen, 0),
            Err(e) => {
                self.log(
                    EventKind::BaselineUpdateDenied,
                    Some(ticket.id),
                    rgen,
                    u64::from(e.code()),
                )?;
                Err(e)
            }
        }
    }

    pub fn cancel_update(&mut self, id: RegionId) -> Result<()> {
        self.require_active()?;
        let (slot, _) = self.locate(id)?;
        self.baselines.cancel(slot)
    }

    // ---- verification ----

    fn violate(
        &mut self,
        slot: usize,
        id: RegionId,
        violation: Violation,
        kind: EventKind,
        detail: u64,
    ) -> Result<Verdict> {
        let resp = self.policy.respond(violation);
        let state = self.state_at(slot)?;
        if state != resp.target {
            self.set_state(slot, id, resp.target, resp.reason)?;
        }
        if resp.target == RegionTrust::Compromised {
            // A compromised region must hold no staged update.
            let _ = self.baselines.cancel(slot);
        }
        let rgen = self.gen_at(slot);
        self.log(kind, Some(id), rgen, detail)?;
        Ok(match resp.target {
            RegionTrust::Compromised => Verdict::Compromised {
                escalate: resp.escalate,
            },
            _ => Verdict::Degraded,
        })
    }

    pub fn verify(&mut self, id: RegionId, view: &dyn MemoryView) -> Result<Verdict> {
        self.require_active()?;
        let (slot, spec) = self.locate(id)?;
        let state = self.state_at(slot)?;
        if !matches!(state, RegionTrust::Trusted | RegionTrust::Degraded) {
            return Err(Self::not_ready(state));
        }
        let m = match measure(&spec, view) {
            Ok(m) => m,
            Err(e) => {
                return self.violate(
                    slot,
                    id,
                    Violation::MeasurementUnavailable,
                    EventKind::MeasurementUnavailable,
                    u64::from(e.code()),
                );
            }
        };
        let class = self.baselines.classify(slot, &m.binding)?;
        match class {
            Match::Neither => {
                let head = prefix_u64(m.binding.as_bytes());
                self.violate(
                    slot,
                    id,
                    Violation::UnauthorizedModification,
                    EventKind::ViolationModification,
                    head,
                )
            }
            Match::Current | Match::Pending => {
                let mut verdict = Verdict::Matched;
                if class == Match::Pending {
                    self.baselines.commit(slot)?;
                    let rgen = self.gen_at(slot);
                    self.log(EventKind::BaselineCommitted, Some(id), rgen, 0)?;
                    verdict = Verdict::UpdateCommitted;
                }
                if state == RegionTrust::Degraded && !self.ceiling_blocks_trust() {
                    self.set_state(slot, id, RegionTrust::Trusted, Reason::MeasurementMatched)?;
                }
                let rgen = self.gen_at(slot);
                self.log(EventKind::MeasurementMatched, Some(id), rgen, 0)?;
                Ok(verdict)
            }
        }
    }

    /// Sweeps every Trusted/Degraded region. Visits all regions even if one
    /// errors; check `Summary::is_clean`.
    pub fn verify_all(&mut self, view: &dyn MemoryView) -> Summary {
        let mut sum = Summary::default();
        let mut ids = [None; MAX_REGIONS];
        for (cell, spec) in ids.iter_mut().zip(self.registry.iter()) {
            *cell = Some(spec.id());
        }
        for id in ids.iter().flatten() {
            let state = self.trust_of(*id);
            if !matches!(state, Some(RegionTrust::Trusted | RegionTrust::Degraded)) {
                sum.skipped = sum.skipped.saturating_add(1);
                continue;
            }
            let r = self.verify(*id, view);
            let bucket = match r {
                Ok(Verdict::Matched) => &mut sum.matched,
                Ok(Verdict::UpdateCommitted) => &mut sum.updated,
                Ok(Verdict::Degraded) => &mut sum.degraded,
                Ok(Verdict::Compromised { .. }) => &mut sum.compromised,
                Err(e) => {
                    if sum.first_error.is_none() {
                        sum.first_error = Some(e);
                    }
                    continue;
                }
            };
            *bucket = bucket.saturating_add(1);
        }
        sum
    }

    /// Checks observed (page-table) permission bits against the registration.
    pub fn observe_permissions(&mut self, id: RegionId, observed_bits: u8) -> Result<Verdict> {
        self.require_active()?;
        let (slot, spec) = self.locate(id)?;
        let state = self.state_at(slot)?;
        if !matches!(
            state,
            RegionTrust::Pending | RegionTrust::Trusted | RegionTrust::Degraded
        ) {
            return Err(Self::not_ready(state));
        }
        if raw_is_wx(observed_bits) {
            return self.violate(
                slot,
                id,
                Violation::WritableExecutableObserved,
                EventKind::ViolationPermission,
                u64::from(observed_bits),
            );
        }
        match Permissions::from_bits(observed_bits) {
            Ok(p) if p == spec.permissions() => Ok(Verdict::Matched),
            _ => self.violate(
                slot,
                id,
                Violation::PermissionDrift,
                EventKind::ViolationPermission,
                u64::from(observed_bits),
            ),
        }
    }

    pub fn revoke(&mut self, id: RegionId) -> Result<()> {
        let (slot, _) = self.locate(id)?;
        let _ = self.baselines.cancel(slot);
        self.set_state(slot, id, RegionTrust::Revoked, Reason::OperatorRevoked)
    }

    // ---- policy and access ----

    pub fn set_mode(&mut self, mode: EnforcementMode) -> Result<()> {
        let any_compromised = self
            .trust
            .iter()
            .any(|r| r.state() == RegionTrust::Compromised);
        match self.policy.set_mode(mode, any_compromised) {
            Ok(()) => {
                let g = self.policy.generation();
                self.log(EventKind::PolicyChanged, None, g, u64::from(mode as u8))
            }
            Err(e) => {
                let g = self.policy.generation();
                self.log(
                    EventKind::PolicyChangeDenied,
                    None,
                    g,
                    u64::from(mode as u8),
                )?;
                Err(e)
            }
        }
    }

    pub fn decide_access(&self, id: RegionId) -> Access {
        if self.phase != Phase::Active {
            return Access::Deny;
        }
        if self.journal_fault && self.policy.mode() == EnforcementMode::Enforce {
            return Access::Deny;
        }
        match self.trust_of(id) {
            Some(state) => decide_access(state, self.policy.mode()),
            None => Access::Deny,
        }
    }
}
