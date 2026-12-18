use crate::h2::ownership::H2Memory;
use super::{error::H3Error, registry::Registry, state::LifecycleState};
pub fn audit<const R: usize, const A: usize, const N: usize>(
    memory: &H2Memory<'_, R, A, N>, registry: &Registry<N>,
) -> Result<(), H3Error> {
    memory.audit()?;
    for (_, record) in registry.iter() {
        match record.state {
            LifecycleState::Reclaimed if record.handle.is_some() => return Err(H3Error::InvariantViolation),
            LifecycleState::Reclaimed => {}
            _ => {
                let handle = record.handle.as_ref().ok_or(H3Error::InvariantViolation)?;
                if !memory.validate(handle) || memory.owner(handle)? != record.owner {
                    return Err(H3Error::Ownership);
                }
                if (record.state == LifecycleState::RollbackPending || record.state == LifecycleState::Failed)
                    && record.last_error.is_none() { return Err(H3Error::InvariantViolation); }
            }
        }
        if record.state == LifecycleState::Reclaiming { return Err(H3Error::TransactionConflict); }
    }
    Ok(())
}
