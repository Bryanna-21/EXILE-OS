use crate::h3::H3Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum H4Error {
    Capacity,
    DuplicateResource,
    InvalidIdentity,
    StaleGeneration,
    OwnerMismatch,
    Referenced,
    Pinned,
    InvalidTransition,
    BackendDetachPending,
    HandoffValidation,
    RegistrationPending,
    ReclaimPending,
    RecoveryPending,
    RegistryCorrupt,
    D5Deferred,
    H3(H3Error),
}
impl From<H3Error> for H4Error {
    fn from(value: H3Error) -> Self {
        Self::H3(value)
    }
}
