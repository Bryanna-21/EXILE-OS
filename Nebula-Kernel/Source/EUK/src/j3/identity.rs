use super::types::DeliveryId;
use crate::j2::types::BindingId;
use core::num::NonZeroU32;

/// Caller-supplied accounting label. It is not authentication; possession of the
/// non-clonable delivery/completion capability is the software authority boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletionOwner(NonZeroU32);
impl CompletionOwner {
    pub const fn new(value: u32) -> Option<Self> {
        match NonZeroU32::new(value) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

/// Stable identity captured from the live J2 binding at admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryIdentity {
    pub id: DeliveryId,
    pub binding_registry_tag: u32,
    pub binding: BindingId,
    pub vector: u8,
    pub sequence: u64,
}
