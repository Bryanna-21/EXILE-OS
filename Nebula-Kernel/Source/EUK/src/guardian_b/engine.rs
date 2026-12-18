use super::{
    a1_adapter::BootGrant,
    audit::Audit,
    context::AccessContext,
    decision::{Decision, DenialReason},
    error::{Error, Result},
    evaluator,
    lifecycle::{Lifecycle, Phase},
    mode::SecurityMode,
    policy::Policy,
    state::SecurityState,
    store::Store,
    update::Staged,
};
use crate::guardian_a2::GrantLevel;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardianEngine {
    life: Lifecycle,
    mode: SecurityMode,
    store: Store,
    audit: Audit,
}
impl GuardianEngine {
    pub const fn new(p: Policy, m: SecurityMode) -> Self {
        Self {
            life: Lifecycle::new(),
            mode: m,
            store: Store::new(p),
            audit: Audit::new(),
        }
    }
    pub fn activate(&mut self, g: &BootGrant) -> Result<()> {
        if g.level() != GrantLevel::Verified {
            return Err(Error::Trust);
        }
        self.life.activate(true)
    }
    pub fn lockdown(&mut self) {
        self.life.lock();
        self.mode = SecurityMode::Lockdown
    }
    pub fn tighten(&mut self, m: SecurityMode) -> Result<()> {
        if !m.tightens(self.mode) {
            return Err(Error::Inactive);
        }
        self.mode = m;
        if m == SecurityMode::Lockdown {
            self.life.lock()
        }
        Ok(())
    }
    pub fn authorize(&mut self, c: &AccessContext) -> Decision {
        let d = match self.life.phase() {
            Phase::Dormant => Decision::Deny(DenialReason::Dormant),
            Phase::Locked => Decision::Deny(DenialReason::Locked),
            Phase::Active => {
                if self.mode.authorizes() {
                    evaluator::evaluate(self.store.policy(), c)
                } else {
                    Decision::Deny(DenialReason::NonEnforcingMode)
                }
            }
        };
        if self.audit.push(d, c, self.store.generation()).is_err() {
            Decision::Deny(DenialReason::AuditFailure)
        } else {
            d
        }
    }
    pub fn stage(&self, p: Policy) -> Result<Staged> {
        self.store.stage(p)
    }
    pub fn commit(&mut self, s: Staged) -> Result<()> {
        self.store.commit(s)
    }
    pub fn state(&self) -> SecurityState {
        SecurityState {
            phase: self.life.phase(),
            mode: self.mode,
            generation: self.store.generation(),
            audit_fault: self.audit.faulted(),
        }
    }
}
