use super::{error::H4Error, teardown::H4Session};

impl<'m, 'a, const R: usize, const A: usize, const N: usize, const S: usize>
    H4Session<'m, 'a, R, A, N, S>
{
    /// Recover one H3 RollbackPending allocation. The original H3 record and handle
    /// remain authoritative; H4 only resumes the transaction after H3 recovery succeeds.
    pub fn recover_resource(&mut self, index: usize) -> Result<(), H4Error> {
        let id = self
            .h3_ids
            .get(index)
            .and_then(|x| *x)
            .ok_or(H4Error::StaleGeneration)?;
        self.statistics.recovery_attempts = self.statistics.recovery_attempts.saturating_add(1);
        self.reclaimer.recover(id)?;
        let h4id = self.h4_ids[index].ok_or(H4Error::StaleGeneration)?;
        self.registry
            .transition(h4id, super::lifecycle::Lifecycle::Registered)?;
        self.transaction.stage = super::transaction::TransactionStage::Registered;
        self.transaction.progress.failed_index = None;
        Ok(())
    }
}
