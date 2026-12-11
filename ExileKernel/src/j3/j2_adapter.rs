use super::{
    error::{J3Error, Result},
    identity::DeliveryIdentity,
};
use crate::{
    irq::IrqTable,
    j2::{
        handle::BindingHandle, lifecycle::BindingState, registry::BindingRegistry, types::BindingId,
    },
};

/// Validate against the authoritative J2 registry and the exact IRQ table used by dispatch.
/// J3 does not copy handler records or infer a binding from a bare vector.
pub fn validate<const B: usize>(
    j2: &BindingRegistry<B>,
    binding: &BindingHandle,
    irq: &IrqTable,
    vector: u8,
) -> Result<(u32, BindingId)> {
    let state = j2.state(binding).map_err(|_| J3Error::BindingUnavailable)?;
    if state != BindingState::Bound {
        return Err(J3Error::BindingUnavailable);
    }
    if !j2.audit(irq).is_clean() {
        return Err(J3Error::BindingUnavailable);
    }
    let vectors = j2
        .vectors(binding)
        .map_err(|_| J3Error::BindingUnavailable)?;
    if !vectors.iter().any(|lease| lease.vector == vector) {
        return Err(J3Error::VectorNotBound);
    }
    if irq.owner_of(vector).is_none() {
        return Err(J3Error::BindingUnavailable);
    }
    Ok((binding.registry_tag(), binding.id()))
}

pub fn matches(identity: &DeliveryIdentity, tag: u32, id: BindingId) -> bool {
    identity.binding_registry_tag == tag && identity.binding == id
}
