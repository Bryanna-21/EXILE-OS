use super::{
    error::{Error, Result},
    status::SecurityState,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryOperation {
    ReadStatus,
    ExportEvidence,
    LoadRecoveryPolicy,
    RepairStorage,
    Reboot,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lockdown {
    state: SecurityState,
    epoch: u64,
}
impl Lockdown {
    pub const fn new() -> Self {
        Self {
            state: SecurityState::Uninitialized,
            epoch: 0,
        }
    }
    pub const fn state(&self) -> SecurityState {
        self.state
    }
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn activate(&mut self) -> Result<()> {
        if self.state != SecurityState::Uninitialized && self.state != SecurityState::Recovery {
            return Err(Error::InvalidTransition);
        }
        self.state = SecurityState::Active;
        self.epoch = self.epoch.checked_add(1).ok_or(Error::SequenceExhausted)?;
        Ok(())
    }
    pub fn restrict(&mut self) -> Result<()> {
        if self.state != SecurityState::Active {
            return Err(Error::InvalidTransition);
        }
        self.state = SecurityState::Restricted;
        Ok(())
    }
    pub fn emergency(&mut self) -> Result<()> {
        if self.state == SecurityState::Uninitialized {
            return Err(Error::InvalidTransition);
        }
        self.state = SecurityState::Lockdown;
        self.epoch = self.epoch.checked_add(1).ok_or(Error::SequenceExhausted)?;
        Ok(())
    }
    pub fn begin_recovery(&mut self, authorized: bool) -> Result<()> {
        if !authorized {
            return Err(Error::RecoveryDenied);
        }
        if self.state != SecurityState::Lockdown && self.state != SecurityState::Degraded {
            return Err(Error::InvalidTransition);
        }
        self.state = SecurityState::Recovery;
        Ok(())
    }
    pub const fn recovery_allowed(&self, op: RecoveryOperation) -> bool {
        if self.state != SecurityState::Lockdown && self.state != SecurityState::Recovery {
            return true;
        }
        match self.state {
            SecurityState::Lockdown => matches!(
                op,
                RecoveryOperation::ReadStatus
                    | RecoveryOperation::ExportEvidence
                    | RecoveryOperation::LoadRecoveryPolicy
                    | RecoveryOperation::Reboot
            ),
            SecurityState::Recovery => true,
            _ => true,
        }
    }
}
