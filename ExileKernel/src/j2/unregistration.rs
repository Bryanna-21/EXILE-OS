use super::{
    error::{J2Error, Result},
    irq_adapter::{self, IrqOperations},
};
use crate::irq::{IrqError, Owner};
/// Idempotently remove only this owner. An absent owner means an earlier removal completed;
/// a different owner is never touched and remains an explicit recovery error.
pub fn remove<T: IrqOperations + ?Sized>(table: &T, vector: u8, owner: Owner) -> Result<()> {
    match table.owner_of(vector) {
        Some(current) if current == owner => irq_adapter::unregister(table, vector, owner),
        Some(_) => Err(J2Error::UnregistrationPending(IrqError::NotOwner)),
        None => Ok(()),
    }
}
