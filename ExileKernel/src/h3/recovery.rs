use crate::h2::ownership::H2Memory;
use super::{error::H3Error, record::AllocationId, registry::Registry, state::LifecycleState};
pub fn recover<const R: usize, const A: usize, const N: usize>(
    memory: &H2Memory<'_, R, A, N>, registry: &mut Registry<N>, id: AllocationId,
) -> Result<(), H3Error> {
    let record = registry.get_mut(id)?;
    if record.state != LifecycleState::RollbackPending && record.state != LifecycleState::Failed {
        return Err(H3Error::InvalidTransition);
    }
    let handle = record.handle.as_ref().ok_or(H3Error::InvariantViolation)?;
    if !memory.validate(handle) { return Err(H3Error::StaleGeneration); }
    record.state.transition(LifecycleState::Eligible)?;
    record.transaction = None;
    record.last_error = None;
    Ok(())
}
