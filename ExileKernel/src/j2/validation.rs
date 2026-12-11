use super::{
    error::{J2Error, Result},
    identity::BindingOwner,
    policy,
    types::{BindingId, VectorList},
};
use crate::j1::snapshot::InterruptLeaseSnapshot;
pub fn from_lease(
    binding: BindingId,
    s: InterruptLeaseSnapshot,
) -> Result<(BindingOwner, VectorList)> {
    if !s.is_active() {
        return Err(J2Error::InvalidLease);
    }
    let mut list = VectorList::empty();
    for lease in s.vectors() {
        if !list.push(lease) {
            return Err(J2Error::InvalidVector);
        }
    }
    policy::validate_vectors(&list, s.holder())?;
    Ok((
        BindingOwner {
            binding,
            lease_registry_tag: s.registry_tag(),
            lease: s.id(),
            device: s.device(),
            holder: s.holder(),
        },
        list,
    ))
}
