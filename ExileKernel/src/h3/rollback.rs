use super::{error::H3Error, record::AllocationId, registry::Registry, state::LifecycleState};
pub fn mark_recoverable<const N: usize>(registry: &mut Registry<N>, id: AllocationId, error: H3Error) -> Result<(), H3Error> {
    let record = registry.get_mut(id)?;
    if record.handle.is_none() { return Err(H3Error::InvariantViolation); }
    if record.state != LifecycleState::RollbackPending && record.state != LifecycleState::Failed {
        return Err(H3Error::InvalidTransition);
    }
    record.last_error = Some(error);
    Ok(())
}
pub fn preserve_handle<const N: usize>(registry: &Registry<N>, id: AllocationId) -> Result<(), H3Error> {
    if registry.get(id)?.handle.is_some() { Ok(()) } else { Err(H3Error::InvariantViolation) }
}
