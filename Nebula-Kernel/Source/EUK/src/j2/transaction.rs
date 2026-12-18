use super::irq_adapter::IrqOperations;
use super::{
    binding::BindingRecord,
    error::{J2Error, Result},
};
/// Roll back every published/claimed IRQ vector in reverse order. Busy retains the bit.
pub fn rollback<T: IrqOperations + ?Sized>(record: &mut BindingRecord, irq: &T) -> Result<()> {
    cleanup(record, irq)
}
pub fn cleanup<T: IrqOperations + ?Sized>(record: &mut BindingRecord, irq: &T) -> Result<()> {
    let mut first = None;
    for i in (0..record.vectors.len()).rev() {
        let bit = 1u32 << i;
        if record.remaining & bit == 0 {
            continue;
        }
        let v = record.vectors.get(i).ok_or(J2Error::InvalidState)?.vector;
        match super::unregistration::remove(irq, v, record.irq_owner) {
            Ok(()) => record.remaining &= !bit,
            Err(e) => {
                if first.is_none() {
                    first = Some(e)
                }
            }
        }
    }
    match first {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
