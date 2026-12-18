use super::error::{J2Error, Result};
use crate::irq::{Handler, IrqError, IrqTable, Owner};

/// Sealing prevents production callers from bypassing the established IRQ table.
pub(super) mod private {
    pub trait Sealed {}
}
impl private::Sealed for IrqTable {}
/// Narrow seam around the established IRQ table. Production uses `IrqTable`; only the
/// test-only mock may implement this contract to inject deterministic partial failures.
#[allow(private_bounds)]
pub trait IrqOperations: private::Sealed {
    fn register(
        &self,
        vector: u8,
        owner: Owner,
        handler: Handler,
        cookie: usize,
    ) -> core::result::Result<(), IrqError>;
    fn deregister(&self, vector: u8, owner: Owner) -> core::result::Result<(), IrqError>;
    fn owner_of(&self, vector: u8) -> Option<Owner>;
}
impl IrqOperations for IrqTable {
    fn register(
        &self,
        vector: u8,
        owner: Owner,
        handler: Handler,
        cookie: usize,
    ) -> core::result::Result<(), IrqError> {
        IrqTable::register(self, vector, owner, handler, cookie)
    }
    fn deregister(&self, vector: u8, owner: Owner) -> core::result::Result<(), IrqError> {
        IrqTable::deregister(self, vector, owner)
    }
    fn owner_of(&self, vector: u8) -> Option<Owner> {
        IrqTable::owner_of(self, vector)
    }
}
pub fn owner(raw: u32) -> Result<Owner> {
    Owner::new(raw).ok_or(J2Error::InvalidLease)
}
pub fn register<T: IrqOperations + ?Sized>(
    table: &T,
    vector: u8,
    owner: Owner,
    handler: Handler,
    cookie: usize,
) -> Result<()> {
    table
        .register(vector, owner, handler, cookie)
        .map_err(J2Error::RegistrationFailed)
}
pub fn unregister<T: IrqOperations + ?Sized>(table: &T, vector: u8, owner: Owner) -> Result<()> {
    table
        .deregister(vector, owner)
        .map_err(J2Error::UnregistrationPending)
}
pub fn owner_matches<T: IrqOperations + ?Sized>(table: &T, vector: u8, owner: Owner) -> bool {
    table.owner_of(vector) == Some(owner)
}
