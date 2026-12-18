//! Durable crash-journal backend contract. No RAM-only implementation is presented as durable.
use super::CrashRecord;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrashStorageError { Unavailable, Full, Corrupt, WriteNotDurable }

pub trait DurableCrashStorage {
    /// Must return only after the record and integrity metadata survive a power loss.
    fn append_durable(&mut self, record: CrashRecord) -> Result<(), CrashStorageError>;
    fn newest(&self, age: usize) -> Result<Option<CrashRecord>, CrashStorageError>;
    fn capacity(&self) -> usize;
}

pub const DURABLE_BACKEND_IMPLEMENTED: bool = false;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_platform_backend_is_claimed() { assert!(!DURABLE_BACKEND_IMPLEMENTED); }
}
