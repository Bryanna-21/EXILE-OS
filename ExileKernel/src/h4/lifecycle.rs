use super::error::H4Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle {
    Active,
    TeardownRequested,
    Validated,
    BackendDetached,
    HandedOff,
    RegistrationPending,
    Registered,
    ReclaimPending,
    RecoveryPending,
    Reclaimed,
}
impl Lifecycle {
    pub const fn terminal(self) -> bool {
        matches!(self, Self::Reclaimed)
    }
    pub fn transition(&mut self, next: Self) -> Result<(), H4Error> {
        let valid = matches!(
            (*self, next),
            (Self::Active, Self::TeardownRequested)
                | (Self::TeardownRequested, Self::Validated)
                | (Self::Validated, Self::BackendDetached)
                | (Self::BackendDetached, Self::HandedOff)
                | (Self::HandedOff, Self::RegistrationPending)
                | (Self::HandedOff, Self::Registered)
                | (Self::RegistrationPending, Self::Registered)
                | (Self::Registered, Self::ReclaimPending)
                | (Self::ReclaimPending, Self::Reclaimed)
                | (Self::ReclaimPending, Self::RecoveryPending)
                | (Self::RecoveryPending, Self::Registered)
        );
        if valid {
            *self = next;
            Ok(())
        } else {
            Err(H4Error::InvalidTransition)
        }
    }
}
