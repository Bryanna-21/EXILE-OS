use crate::h2::ownership::H2Memory;
use super::{error::H3Error, record::AllocationId, registry::Registry, state::LifecycleState, transaction::{ReclaimTransaction, TransactionState}};

pub fn execute<const R: usize, const A: usize, const N: usize>(
    memory: &mut H2Memory<'_, R, A, N>, registry: &mut Registry<N>,
    id: AllocationId, transaction: &mut ReclaimTransaction,
) -> Result<u64, H3Error> {
    let record = registry.get_mut(id)?;
    if record.state != LifecycleState::Planned || record.transaction != Some(transaction.id.0) {
        return Err(H3Error::TransactionConflict);
    }
    record.state.transition(LifecycleState::Reclaiming)?;
    transaction.transition(TransactionState::Executing)?;
    let pages = record.pages;
    let next_released_pages = transaction.released_pages.checked_add(pages)
        .ok_or(H3Error::ArithmeticOverflow)?;
    let handle = record.handle.as_mut().ok_or(H3Error::InvalidId)?;
    match memory.release(handle) {
        Ok(()) => {
            record.handle = None;
            record.state.transition(LifecycleState::Reclaimed)?;
            record.transaction = None;
            transaction.released_pages = next_released_pages;
            transaction.transition(TransactionState::Committed)?;
            Ok(pages)
        }
        Err(error) => {
            record.attempts = record.attempts.saturating_add(1);
            record.last_error = Some(H3Error::H2(error));
            record.state.transition(LifecycleState::RollbackPending)?;
            transaction.transition(TransactionState::Partial)?;
            Err(H3Error::H2(error))
        }
    }
}
