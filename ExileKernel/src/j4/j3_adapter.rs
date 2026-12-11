//! J3 delivery correlation only; this adapter does not dispatch or complete deliveries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J3DeliveryIdentity {
    pub slot: u16,
    pub generation: u32,
}
pub fn identify(handle: &crate::j3::types::DeliveryHandle) -> J3DeliveryIdentity {
    let id = handle.id();
    J3DeliveryIdentity {
        slot: id.slot(),
        generation: id.generation(),
    }
}
