use crate::g3;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum J1Error {
    InvalidRegistryTag,
    InvalidDevice,
    UnknownDevice,
    InvalidVectorCount,
    InvalidMsiCount,
    PolicyDenied,
    RegistryFull,
    VectorPoolExhausted,
    Capacity,
    ForeignHandle,
    StaleHandle,
    WrongHolder,
    HandlerBound,
    InvalidState,
    RecoveryRequired,
}
pub type Result<T> = core::result::Result<T, J1Error>;
impl From<g3::Error> for J1Error {
    fn from(value: g3::Error) -> Self {
        match value {
            g3::Error::VectorExhausted => Self::VectorPoolExhausted,
            g3::Error::InvalidVector => Self::InvalidVectorCount,
            g3::Error::StaleLease => Self::StaleHandle,
            g3::Error::PolicyDenied => Self::PolicyDenied,
            _ => Self::InvalidState,
        }
    }
}
