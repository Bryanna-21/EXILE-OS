use super::{
    generation::InterruptId, identity::HolderId, lifecycle::ReservationState,
    request::DeliveryMode, vector_set::VectorSet,
};
use crate::e2::device_id::DeviceId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptRecord {
    pub(super) id: InterruptId,
    pub(super) device: DeviceId,
    pub(super) holder: HolderId,
    pub(super) mode: DeliveryMode,
    pub(super) requested: u8,
    pub(super) state: ReservationState,
    pub(super) vectors: VectorSet,
    pub(super) handler_bound: bool,
}
impl InterruptRecord {
    pub const fn id(&self) -> InterruptId {
        self.id
    }
    pub const fn device(&self) -> DeviceId {
        self.device
    }
    pub const fn holder(&self) -> HolderId {
        self.holder
    }
    pub const fn mode(&self) -> DeliveryMode {
        self.mode
    }
    pub const fn requested(&self) -> u8 {
        self.requested
    }
    pub const fn state(&self) -> ReservationState {
        self.state
    }
    pub const fn vector_count(&self) -> usize {
        self.vectors.len()
    }
    pub fn vectors(&self) -> impl Iterator<Item = crate::g3::interrupt::VectorLease> + '_ {
        self.vectors.iter()
    }
}
