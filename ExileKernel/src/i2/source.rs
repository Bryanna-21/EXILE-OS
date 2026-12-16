use crate::e2::device_id::DeviceId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptSource {
    Legacy { irq: u8 },
    Gsi { gsi: u32 },
    Msi { device: DeviceId },
    Msix { device: DeviceId, entry: u16 },
}
impl InterruptSource {
    pub const fn device(&self) -> Option<DeviceId> {
        match *self {
            Self::Msi { device } | Self::Msix { device, .. } => Some(device),
            _ => None,
        }
    }
    pub const fn is_message(&self) -> bool {
        matches!(self, Self::Msi { .. } | Self::Msix { .. })
    }
}
