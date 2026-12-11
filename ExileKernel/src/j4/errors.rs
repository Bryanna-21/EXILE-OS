#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum J4Error {
    InvalidRegistryTag,
    InvalidIdentity,
    DuplicateIdentity,
    Capacity,
    StaleHandle,
    ForeignHandle,
    InvalidState,
    ReservedSource,
    UnsupportedController,
    UnsupportedOperation,
    CapabilityMismatch,
    DestinationRejected,
    IncompatibleSource,
    RouteConflict,
    WrongOwner,
    InUse,
    CounterOverflow,
    GenerationExhausted,
    PolicyDenied,
    AuditFailed,
}
pub type Result<T> = core::result::Result<T, J4Error>;
