//! Read-only identity bridge to the authoritative J1 lease. It does not claim or release it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J1LeaseIdentity {
    pub registry_tag: u32,
    pub slot: u16,
    pub generation: u32,
    pub holder: u32,
    pub device: crate::e2::device_id::DeviceId,
}
pub fn describe(handle: &crate::j1::handle::InterruptHandle) -> J1LeaseIdentity {
    let id = handle.id();
    J1LeaseIdentity {
        registry_tag: handle.registry_tag(),
        slot: id.slot(),
        generation: id.generation().get(),
        holder: handle.holder().get(),
        device: handle.device(),
    }
}
