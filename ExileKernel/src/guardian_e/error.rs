#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Truncated,
    InvalidLength,
    InvalidVersion,
    UnsupportedProtocol,
    MalformedHeader,
    Fragmented,
    TableFull,
    InvalidState,
    Denied,
    RateLimited,
}
pub type Result<T> = core::result::Result<T, Error>;
