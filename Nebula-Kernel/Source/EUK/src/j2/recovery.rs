use super::{binding::BindingRecord, error::Result, irq_adapter::IrqOperations, transaction};
/// Retry all outstanding vector removals; preserve the exact IRQ failure for the caller.
pub fn retry<T: IrqOperations + ?Sized>(record: &mut BindingRecord, irq: &T) -> Result<()> {
    transaction::cleanup(record, irq)
}
