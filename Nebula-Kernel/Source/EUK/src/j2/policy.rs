use super::{
    error::{J2Error, Result},
    types::VectorList,
};
use crate::{irq, j1::identity::HolderId};
/// J1 supplies complete G3 leases; J2 validates owner, generation and IRQ eligibility only.
pub fn validate_vectors(v: &VectorList, holder: HolderId) -> Result<()> {
    if v.is_empty() || v.len() > crate::j1::MAX_VECTORS_PER_REQUEST {
        return Err(J2Error::InvalidVector);
    }
    let mut seen = [false; 256];
    let mut generations = [0u32; crate::j1::MAX_VECTORS_PER_REQUEST];
    let mut count = 0usize;
    for lease in v.iter() {
        let n = lease.vector;
        if lease.owner != holder.get() || lease.generation == 0 {
            return Err(J2Error::InvalidLease);
        }
        if !irq::is_registrable(n) {
            return Err(J2Error::InvalidVector);
        }
        if seen[n as usize] || generations[..count].contains(&lease.generation) {
            return Err(J2Error::DuplicateVector);
        }
        seen[n as usize] = true;
        generations[count] = lease.generation;
        count += 1;
    }
    Ok(())
}
