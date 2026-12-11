use super::{
    error::{J2Error, Result},
    irq_adapter::{self, IrqOperations},
};
use crate::irq::{self, Handler, Owner};
/// Validate vector eligibility, then publish only through the established IRQ table.
pub fn publish<T: IrqOperations + ?Sized>(
    table: &T,
    vector: u8,
    owner: Owner,
    handler: Handler,
    cookie: usize,
) -> Result<()> {
    if !irq::is_registrable(vector) {
        return Err(J2Error::InvalidVector);
    }
    irq_adapter::register(table, vector, owner, handler, cookie)
}
