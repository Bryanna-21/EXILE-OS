#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenialReason {
    Dormant,
    Locked,
    NoRule,
    ExplicitDeny,
    AuditFailure,
    NonEnforcingMode,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow(u32),
    Deny(DenialReason),
}
impl Decision {
    pub const fn allowed(self) -> bool {
        matches!(self, Self::Allow(_))
    }
}
