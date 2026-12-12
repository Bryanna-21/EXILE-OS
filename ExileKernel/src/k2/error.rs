#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum K2Error {
    InvalidState,
    InvalidRange,
    Overflow,
    Unaligned,
    WritableExecutable,
    NotFound,
    Duplicate,
    Ownership,
    Backend,
    InterruptsActive,
    QueueFull,
    GenerationExhausted,
    Unsupported,
}
