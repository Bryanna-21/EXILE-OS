//! Read-only validation bridge. J2 and the existing IRQ table remain authoritative.
use crate::j4::errors::{J4Error, Result};
use crate::{
    irq::IrqTable,
    j2::{handle::BindingHandle, lifecycle::BindingState, registry::BindingRegistry},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J2BindingIdentity {
    pub registry_tag: u32,
    pub slot: u16,
    pub generation: u32,
    pub vector: u8,
}
pub fn validate<const N: usize>(
    j2: &BindingRegistry<N>,
    h: &BindingHandle,
    irq: &IrqTable,
    vector: u8,
) -> Result<J2BindingIdentity> {
    if j2.state(h).map_err(|_| J4Error::StaleHandle)? != BindingState::Bound {
        return Err(J4Error::InvalidState);
    }
    if !j2.audit(irq).is_clean() {
        return Err(J4Error::AuditFailed);
    }
    if !j2
        .vectors(h)
        .map_err(|_| J4Error::StaleHandle)?
        .iter()
        .any(|v| v.vector == vector)
    {
        return Err(J4Error::InvalidIdentity);
    }
    Ok(J2BindingIdentity {
        registry_tag: h.registry_tag(),
        slot: h.id().slot(),
        generation: h.id().generation(),
        vector,
    })
}
