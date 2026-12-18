//! H2 ownership-layer errors. The underlying H1 allocator remains authoritative.
use crate::frame_alloc::FrameError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum H2Error {
    InvalidConstraints,
    OutOfMemory,
    MetadataExhausted,
    StaleHandle,
    ReferenceOverflow,
    ReferenceUnderflow,
    PinOverflow,
    PinUnderflow,
    OwnershipMismatch,
    AddressLimit,
    LeaseIdExhausted,
    InstanceIdExhausted,
    SlotGenerationExhausted,
    Busy,
    Closed,
    InvariantViolation,
    Allocator(FrameError),
}

impl From<FrameError> for H2Error {
    fn from(value: FrameError) -> Self { Self::Allocator(value) }
}
