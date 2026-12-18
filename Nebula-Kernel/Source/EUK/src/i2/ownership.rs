use crate::e2::device_id::DeviceId;
pub trait DeviceDirectory {
    fn knows(&self, device: DeviceId) -> bool;
}
