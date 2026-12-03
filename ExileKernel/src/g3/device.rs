//! Immutable identity snapshot used for driver matching and metadata binding.
use super::{bdf::Bdf, driver::DeviceKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciDevice {
    pub key: DeviceKey,
    pub header_type: u8,
    pub multifunction: bool,
}

impl PciDevice {
    pub const fn bdf(self) -> Bdf {
        self.key.bdf
    }
}
