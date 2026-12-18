//! Reservation request, record and handle types, plus the conflict rule.
use super::resource::ResourceDescriptor;
use super::types::{HolderId, ReservationState, ResourceId, Sharing};
use crate::e2::device_id::DeviceId;

#[derive(Debug, Clone, Copy)]
pub struct ReservationRequest {
    pub descriptor: ResourceDescriptor,
    pub holder: HolderId,
    pub sharing: Sharing,
}

/// Proof of a reservation. Deliberately neither `Clone` nor `Copy`: a handle cannot be
/// duplicated, and holding one never grants access to hardware (see `policy`).
#[derive(Debug, PartialEq, Eq)]
pub struct ReservationHandle {
    pub(crate) tag: u32,
    pub(crate) id: ResourceId,
    pub(crate) device: DeviceId,
    pub(crate) holder: HolderId,
}
impl ReservationHandle {
    pub const fn id(&self) -> ResourceId {
        self.id
    }
    pub const fn device(&self) -> DeviceId {
        self.device
    }
    pub const fn holder(&self) -> HolderId {
        self.holder
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ReservationRecord {
    pub(crate) id: ResourceId,
    pub(crate) descriptor: ResourceDescriptor,
    pub(crate) holder: HolderId,
    pub(crate) sharing: Sharing,
    pub(crate) state: ReservationState,
}
impl ReservationRecord {
    pub const fn id(&self) -> ResourceId {
        self.id
    }
    pub const fn descriptor(&self) -> &ResourceDescriptor {
        &self.descriptor
    }
    pub const fn holder(&self) -> HolderId {
        self.holder
    }
    pub const fn sharing(&self) -> Sharing {
        self.sharing
    }
    pub const fn state(&self) -> ReservationState {
        self.state
    }
}

/// Two reservations conflict when their ranges overlap, unless both opt into `SameDevice`
/// sharing and belong to the same device.
pub fn conflicts(
    a: &ResourceDescriptor,
    a_sharing: Sharing,
    b: &ResourceDescriptor,
    b_sharing: Sharing,
) -> bool {
    if !a.range().overlaps(b.range()) {
        return false;
    }
    let shared = a_sharing == Sharing::SameDevice
        && b_sharing == Sharing::SameDevice
        && a.owner() == b.owner();
    !shared
}

/// Identical device + kind + range: a duplicate request rather than a mere overlap.
pub fn is_duplicate(a: &ResourceDescriptor, b: &ResourceDescriptor) -> bool {
    a.owner() == b.owner() && a.kind() == b.kind() && a.range() == b.range()
}
