use crate::h2::{error::H2Error, owner::FrameOwner, ownership::H2Memory};
use super::error::H3Error;

pub fn verify<const R: usize, const A: usize, const N: usize>(
    memory: &H2Memory<'_, R, A, N>, handle: &crate::h2::handle::H2FrameHandle,
    expected: FrameOwner,
) -> Result<(), H3Error> {
    if !memory.validate(handle) { return Err(H3Error::H2(H2Error::StaleHandle)); }
    if memory.owner(handle)? != expected { return Err(H3Error::Ownership); }
    Ok(())
}
