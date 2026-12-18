#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Inactive,
    InvalidRequest,
    Denied,
    EvidenceCapacity,
    ControlPlane,
}
pub type Result<T> = core::result::Result<T, Error>;
