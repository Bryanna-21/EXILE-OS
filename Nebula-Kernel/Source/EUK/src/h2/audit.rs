//! Read-only H1/H2 invariant checks suitable for the boot path.
use crate::frame_alloc::{FrameAllocator, FrameError};
use super::{error::H2Error, ownership::H2Memory, reservation};
pub fn allocator<const R: usize, const A: usize>(a: &FrameAllocator<R, A>) -> Result<(), FrameError> { a.audit() }
pub fn handoff<const R: usize, const A: usize>(a: &FrameAllocator<R, A>) -> Result<(), H2Error> {
    a.audit().map_err(H2Error::Allocator)?;
    reservation::validate_handoff(a.stats())
}
pub fn ownership<const R: usize, const A: usize, const N: usize>(m: &H2Memory<'_, R, A, N>) -> Result<(), H2Error> { m.audit() }
