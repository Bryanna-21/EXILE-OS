//! Process-owned frame allocation adapter; teardown releases each lease explicitly.
use super::{constraints::AllocationConstraints, error::H2Error, handle::H2FrameHandle,
    owner::FrameOwner, ownership::H2Memory};
pub fn allocate_process<const R: usize, const A: usize, const N: usize>(
    memory: &mut H2Memory<'_, R, A, N>, process_id: u64, pages: u64,
) -> Result<H2FrameHandle, H2Error> {
    memory.allocate(FrameOwner::Process(process_id), AllocationConstraints::new(pages))
}
pub fn release_process<const R: usize, const A: usize, const N: usize>(
    memory: &mut H2Memory<'_, R, A, N>, process_id: u64, handle: &mut H2FrameHandle,
) -> Result<(), H2Error> {
    if memory.owner(handle)? != FrameOwner::Process(process_id) { return Err(H2Error::OwnershipMismatch); }
    memory.release(handle)
}
