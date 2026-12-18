//! Page-table frame ownership helpers. Mapping code retains the returned lease until teardown.
use super::{error::H2Error, handle::H2FrameHandle, ownership::H2Memory, owner::FrameOwner, constraints::AllocationConstraints};
pub fn allocate_table<const R: usize, const A: usize, const N: usize>(
    memory: &mut H2Memory<'_, R, A, N>,
) -> Result<H2FrameHandle, H2Error> {
    memory.allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
}
pub fn release_table<const R: usize, const A: usize, const N: usize>(
    memory: &mut H2Memory<'_, R, A, N>, handle: &mut H2FrameHandle,
) -> Result<(), H2Error> {
    if memory.owner(handle)? != FrameOwner::PageTable { return Err(H2Error::OwnershipMismatch); }
    memory.release(handle)
}
