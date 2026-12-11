use super::error::{J3Error, Result};

/// Delivery-level in-flight accounting spans admission through terminal acknowledgement,
/// cancellation or deferred completion. Handler execution itself remains counted by IrqTable.
pub(super) fn acquire(current: u32, limit: u32) -> Result<u32> {
    if current >= limit {
        return Err(J3Error::Capacity);
    }
    current.checked_add(1).ok_or(J3Error::AccountingInvariant)
}
pub(super) fn release(current: u32) -> Result<u32> {
    current.checked_sub(1).ok_or(J3Error::AccountingInvariant)
}
