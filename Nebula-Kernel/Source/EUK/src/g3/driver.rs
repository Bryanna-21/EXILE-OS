//! Static driver declarations. Executable callbacks are intentionally absent in G3.
use super::bdf::Bdf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
    pub subvendor: u16,
    pub subdevice: u16,
    pub class: Option<u8>,
    pub subclass: Option<u8>,
    pub prog_if: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriverDescriptor {
    pub id: u32,
    pub name: &'static str,
    pub priority: u8,
    pub match_id: PciId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceKey {
    pub bdf: Bdf,
    pub vendor: u16,
    pub device: u16,
    pub subvendor: u16,
    pub subdevice: u16,
    pub class: u8,
    pub subclass: u8,
    pub prog_if: u8,
}
