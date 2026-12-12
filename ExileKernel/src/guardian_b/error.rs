#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidId,
    Full,
    Duplicate,
    Stale,
    Generation,
    Audit,
    Inactive,
    Locked,
    Trust,
}
pub type Result<T> = core::result::Result<T, Error>;
