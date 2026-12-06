use super::error::H3Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    Registered, Eligible, Planned, Reclaiming, Reclaimed,
    Protected, Deferred, Failed, RollbackPending, Quarantined,
}
impl LifecycleState {
    pub fn can_transition(self, next: Self) -> bool {
        use LifecycleState::*;
        matches!((self, next),
            (Registered, Eligible | Protected | Deferred | Quarantined)
            | (Eligible, Planned | Protected | Deferred | Registered | Quarantined)
            | (Planned, Reclaiming | Eligible | Deferred | Quarantined)
            | (Reclaiming, Reclaimed | Failed | RollbackPending | Quarantined)
            | (Failed, Eligible | RollbackPending | Quarantined)
            | (RollbackPending, Eligible | Quarantined | Reclaimed)
            | (Deferred, Eligible | Protected | Registered | Quarantined)
            | (Protected, Registered | Eligible | Quarantined)
            | (Quarantined, RollbackPending)
        )
    }
    pub fn transition(&mut self, next: Self) -> Result<(), H3Error> {
        if !self.can_transition(next) { return Err(H3Error::InvalidTransition); }
        *self = next;
        Ok(())
    }
    pub const fn terminal(self) -> bool { matches!(self, Self::Reclaimed) }
}
