use crate::e2::device_id::DeviceId;
use core::num::NonZeroU32;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HolderId(NonZeroU32);
impl HolderId {
    pub fn new(raw: u32) -> Result<Self, ()> {
        NonZeroU32::new(raw).map(Self).ok_or(())
    }
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}
/// Read-only identity authority; E2 DeviceId generations are never manufactured by J1.
pub trait DeviceAuthority {
    fn is_registered(&self, device: DeviceId) -> bool;
}
