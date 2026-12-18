//! Checked arithmetic and rollback bookkeeping primitives for H2 operations.
use super::error::H2Error;
pub fn checked_bytes(pages: u64) -> Result<u64, H2Error> { pages.checked_mul(4096).ok_or(H2Error::InvalidConstraints) }
pub fn checked_end(start: u64, pages: u64) -> Result<u64, H2Error> { start.checked_add(checked_bytes(pages)?).ok_or(H2Error::InvalidConstraints) }
