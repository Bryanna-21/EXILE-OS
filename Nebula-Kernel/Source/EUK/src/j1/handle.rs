use super::{generation::InterruptId, identity::HolderId};
use crate::e2::device_id::DeviceId;
/// Non-clonable proof of one device-bound interrupt allocation.
#[derive(Debug, PartialEq, Eq)]
pub struct InterruptHandle {
    pub(super) tag: u32,
    pub(super) id: InterruptId,
    pub(super) device: DeviceId,
    pub(super) holder: HolderId,
}
impl InterruptHandle {
    pub const fn registry_tag(&self) -> u32 {
        self.tag
    }
    pub const fn id(&self) -> InterruptId {
        self.id
    }
    pub const fn device(&self) -> DeviceId {
        self.device
    }
    pub const fn holder(&self) -> HolderId {
        self.holder
    }
}
/// Registry- and generation-bound recovery ticket; it grants no hardware permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryTicket {
    pub(super) tag: u32,
    pub(super) id: InterruptId,
}
