use super::{
    admin::{AdminPrincipal, AdminRights},
    error::{Error, Result},
    lockdown::RecoveryOperation,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryGrant {
    pub principal: u64,
    pub operations: u8,
    pub expires_at: u64,
    pub generation: u32,
}
impl RecoveryGrant {
    pub fn validate(
        self,
        a: AdminPrincipal,
        op: RecoveryOperation,
        now: u64,
        authenticated: bool,
    ) -> Result<()> {
        a.authorize(AdminRights::RECOVERY, authenticated)?;
        if self.principal != a.id || self.generation == 0 || now > self.expires_at {
            return Err(Error::RecoveryDenied);
        }
        let bit = match op {
            RecoveryOperation::ReadStatus => 1,
            RecoveryOperation::ExportEvidence => 2,
            RecoveryOperation::LoadRecoveryPolicy => 4,
            RecoveryOperation::RepairStorage => 8,
            RecoveryOperation::Reboot => 16,
        };
        if self.operations & bit == 0 {
            Err(Error::RecoveryDenied)
        } else {
            Ok(())
        }
    }
}
