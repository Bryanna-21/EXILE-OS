use crate::h2::{owner::FrameOwner, ownership::H2Memory};
use super::{error::H3Error, pin_check, record::AllocationRecord, reference_check, reservation::ReservationBook};

pub fn check<const R: usize, const A: usize, const N: usize, const Q: usize>(
    memory: &H2Memory<'_, R, A, N>, record: &AllocationRecord,
    expected_owner: FrameOwner, reservations: &ReservationBook<Q>,
) -> Result<(), H3Error> {
    if !record.reclaimable { return Err(H3Error::NotReclaimable); }
    if record.state.terminal() { return Err(H3Error::AlreadyReclaimed); }
    if record.state == super::state::LifecycleState::Quarantined { return Err(H3Error::Quarantined); }
    let handle = record.handle.as_ref().ok_or(H3Error::InvalidId)?;
    super::owner_check::verify(memory, handle, expected_owner)?;
    pin_check::verify(record)?;
    reference_check::verify(record)?;
    if reservations.overlaps(handle.physical(), handle.pages())? { return Err(H3Error::Reserved); }
    Ok(())
}
