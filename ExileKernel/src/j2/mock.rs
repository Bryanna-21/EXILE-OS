use super::irq_adapter::IrqOperations;
use crate::irq::{is_registrable, Handler, IrqError, Owner};
use core::sync::atomic::{AtomicU32, Ordering};
/// Deterministic adapter mock. It models vector ownership only, not handler execution or hardware.
pub struct MockIrq {
    owners: [AtomicU32; 256],
    fail_register: AtomicU32,
    fail_deregister: AtomicU32,
    fail_deregister_count: AtomicU32,
}
impl MockIrq {
    pub fn new() -> Self {
        Self {
            owners: core::array::from_fn(|_| AtomicU32::new(0)),
            fail_register: AtomicU32::new(0),
            fail_deregister: AtomicU32::new(0),
            fail_deregister_count: AtomicU32::new(0),
        }
    }
    pub fn fail_registration_on(&self, vector: u8) {
        self.fail_register.store(vector as u32, Ordering::Release)
    }
    pub fn fail_deregistration_once_on(&self, vector: u8) {
        self.fail_deregister.store(vector as u32, Ordering::Release);
        self.fail_deregister_count.store(1, Ordering::Release)
    }
}
impl Default for MockIrq {
    fn default() -> Self {
        Self::new()
    }
}
impl super::irq_adapter::private::Sealed for MockIrq {}
impl IrqOperations for MockIrq {
    fn register(
        &self,
        vector: u8,
        owner: Owner,
        _handler: Handler,
        _cookie: usize,
    ) -> core::result::Result<(), IrqError> {
        if !is_registrable(vector) {
            return Err(IrqError::NotRegistrable);
        }
        if self.fail_register.load(Ordering::Acquire) == vector as u32 {
            return Err(IrqError::InUse);
        }
        self.owners[vector as usize]
            .compare_exchange(0, owner.id(), Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| IrqError::InUse)
    }
    fn deregister(&self, vector: u8, owner: Owner) -> core::result::Result<(), IrqError> {
        if self.fail_deregister.load(Ordering::Acquire) == vector as u32
            && self
                .fail_deregister_count
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    if n > 0 {
                        Some(n - 1)
                    } else {
                        None
                    }
                })
                .is_ok()
        {
            return Err(IrqError::Busy);
        }
        self.owners[vector as usize]
            .compare_exchange(owner.id(), 0, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| IrqError::NotOwner)
    }
    fn owner_of(&self, vector: u8) -> Option<Owner> {
        Owner::new(self.owners[vector as usize].load(Ordering::Acquire))
    }
}
