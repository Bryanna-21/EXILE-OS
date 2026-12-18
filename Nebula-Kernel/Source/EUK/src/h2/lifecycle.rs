//! Boot-time integration probe: real H1 handoff allocator -> H2 lease -> release.
use crate::frame_alloc::FrameAllocator;
use super::{constraints::AllocationConstraints, error::H2Error, owner::FrameOwner, ownership::H2Memory};
pub fn boot_self_check<const R: usize, const A: usize>(a: &mut FrameAllocator<R, A>) -> Result<(), H2Error> {
    let before = a.free_pages();
    {
        let mut h2 = H2Memory::<R, A, 4>::new(a);
        let mut probe = h2.allocate(FrameOwner::Kernel, AllocationConstraints::new(1))?;
        if !h2.validate(&probe) { return Err(H2Error::InvariantViolation); }
        h2.audit()?;
        h2.release(&mut probe)?;
        h2.audit()?;
        h2.shutdown()?;
    }
    if a.free_pages() != before { return Err(H2Error::InvariantViolation); }
    Ok(())
}
