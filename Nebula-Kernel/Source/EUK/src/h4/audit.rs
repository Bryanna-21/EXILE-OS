use super::{error::H4Error, registry::Registry, transaction::TeardownTransaction};

pub fn audit<const N: usize>(
    registry: &Registry<N>,
    transaction: &TeardownTransaction,
) -> Result<(), H4Error> {
    registry.audit()?;
    if transaction.progress.registered > transaction.progress.resources
        || transaction.progress.reclaimed > transaction.progress.registered
        || (transaction.stage == super::transaction::TransactionStage::Complete
            && transaction.progress.reclaimed != transaction.progress.resources)
    {
        return Err(H4Error::RegistryCorrupt);
    }
    Ok(())
}
