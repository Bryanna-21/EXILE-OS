use super::{error::H3Error, record::AllocationId, registry::Registry, state::LifecycleState};
pub fn defer<const N: usize>(registry: &mut Registry<N>, id: AllocationId) -> Result<(), H3Error> {
    registry.get_mut(id)?.state.transition(LifecycleState::Deferred)
}
pub fn make_eligible<const N: usize>(registry: &mut Registry<N>, id: AllocationId) -> Result<(), H3Error> {
    registry.get_mut(id)?.state.transition(LifecycleState::Eligible)
}
