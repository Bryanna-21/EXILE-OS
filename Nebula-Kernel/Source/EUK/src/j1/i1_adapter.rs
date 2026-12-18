use super::identity::DeviceAuthority;
use crate::{e2::device_id::DeviceId, i1::device::DeviceTable};
/// I1 is the source of truth for which generation-qualified devices are known to J1.
impl<const D: usize> DeviceAuthority for DeviceTable<D> {
    fn is_registered(&self, device: DeviceId) -> bool {
        self.bars(device).is_some()
    }
}
