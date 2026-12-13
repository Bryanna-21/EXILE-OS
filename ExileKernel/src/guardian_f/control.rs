use super::{
    admin::{AdminPrincipal, AdminRights},
    error::{Error, Result},
    lockdown::{Lockdown, RecoveryOperation},
    policy::{ControlRule, PolicyStore},
    status::{SecurityState, Status},
};
#[derive(Clone, Copy)]
pub struct ControlPlane {
    pub status: Status,
    pub lockdown: Lockdown,
    pub policy: PolicyStore,
}
impl ControlPlane {
    pub const fn new() -> Self {
        Self {
            status: Status::new(),
            lockdown: Lockdown::new(),
            policy: PolicyStore::new(),
        }
    }
    pub fn activate(&mut self, tick: u64) -> Result<()> {
        self.lockdown.activate()?;
        self.status.state = SecurityState::Active;
        self.status.last_transition = tick;
        self.status.policy_version = self.policy.version();
        Ok(())
    }
    pub fn update_policy(
        &mut self,
        a: AdminPrincipal,
        auth: bool,
        expected: u64,
        rules: &[ControlRule],
    ) -> Result<u64> {
        if matches!(
            self.status.state,
            SecurityState::Lockdown | SecurityState::Recovery
        ) {
            return Err(Error::Locked);
        }
        a.authorize(AdminRights::POLICY, auth)?;
        let v = self.policy.replace(expected, rules, true)?;
        self.status.policy_version = v;
        Ok(v)
    }
    pub fn emergency_lockdown(&mut self, a: AdminPrincipal, auth: bool, tick: u64) -> Result<()> {
        a.authorize(AdminRights::LOCKDOWN, auth)?;
        self.lockdown.emergency()?;
        self.status.state = SecurityState::Lockdown;
        self.status.last_transition = tick;
        Ok(())
    }
    pub fn recover(
        &mut self,
        a: AdminPrincipal,
        auth: bool,
        op: RecoveryOperation,
        tick: u64,
    ) -> Result<()> {
        a.authorize(AdminRights::RECOVERY, auth)?;
        if !self.lockdown.recovery_allowed(op) {
            return Err(Error::RecoveryDenied);
        }
        match op {
            RecoveryOperation::ReadStatus
            | RecoveryOperation::ExportEvidence
            | RecoveryOperation::Reboot => Ok(()),
            RecoveryOperation::LoadRecoveryPolicy => {
                if self.lockdown.state() != SecurityState::Recovery {
                    self.lockdown.begin_recovery(true)?;
                    self.status.state = SecurityState::Recovery;
                    self.status.last_transition = tick;
                }
                Ok(())
            }
            RecoveryOperation::RepairStorage => {
                if self.lockdown.state() == SecurityState::Recovery {
                    Ok(())
                } else {
                    Err(Error::RecoveryDenied)
                }
            }
        }
    }
}
impl Default for ControlPlane {
    fn default() -> Self {
        Self::new()
    }
}
