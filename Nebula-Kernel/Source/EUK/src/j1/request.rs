use super::identity::HolderId;
use crate::e2::device_id::DeviceId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    Msi,
    Msix,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptRequest {
    pub device: DeviceId,
    pub holder: HolderId,
    pub mode: DeliveryMode,
    pub vectors: u8,
}
