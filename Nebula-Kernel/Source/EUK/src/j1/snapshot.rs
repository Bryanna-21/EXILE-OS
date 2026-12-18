use super::{
    MAX_VECTORS_PER_REQUEST, generation::InterruptId, identity::HolderId,
    lifecycle::ReservationState, record::InterruptRecord,
};
use crate::{e2::device_id::DeviceId, g3::interrupt::VectorLease};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptLeaseSnapshot {
    registry_tag: u32,
    id: InterruptId,
    device: DeviceId,
    holder: HolderId,
    state: ReservationState,
    vectors: [Option<VectorLease>; MAX_VECTORS_PER_REQUEST],
    len: u8,
}
impl InterruptLeaseSnapshot {
    pub(super) fn from_record(r: InterruptRecord, registry_tag: u32) -> Self {
        let mut vectors = [None; MAX_VECTORS_PER_REQUEST];
        let mut len = 0usize;
        for lease in r.vectors.iter() {
            if len < vectors.len() {
                vectors[len] = Some(lease);
                len += 1
            }
        }
        Self {
            registry_tag,
            id: r.id,
            device: r.device,
            holder: r.holder,
            state: r.state,
            vectors,
            len: len as u8,
        }
    }
    pub const fn registry_tag(self) -> u32 {
        self.registry_tag
    }
    pub const fn id(self) -> InterruptId {
        self.id
    }
    pub const fn device(self) -> DeviceId {
        self.device
    }
    pub const fn holder(self) -> HolderId {
        self.holder
    }
    pub const fn is_active(self) -> bool {
        matches!(self.state, ReservationState::Active)
    }
    pub fn vectors(&self) -> impl Iterator<Item = VectorLease> + '_ {
        self.vectors[..self.len as usize].iter().flatten().copied()
    }
    pub const fn len(self) -> usize {
        self.len as usize
    }
}
