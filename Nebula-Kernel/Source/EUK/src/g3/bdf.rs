//! Validated PCI segment:bus:device.function identity.
use super::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bdf {
    pub segment: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl Bdf {
    pub const fn new(segment: u16, bus: u8, device: u8, function: u8) -> Result<Self> {
        if device >= 32 || function >= 8 {
            Err(Error::InvalidBdf)
        } else {
            Ok(Self { segment, bus, device, function })
        }
    }

    pub const fn config_address(self, offset: u16) -> Result<u32> {
        if self.segment != 0 {
            return Err(Error::InvalidBdf);
        }
        if self.device >= 32 || self.function >= 8 {
            return Err(Error::InvalidBdf);
        }
        if offset >= 256 || offset & 3 != 0 {
            return Err(Error::InvalidOffset);
        }
        Ok(
            0x8000_0000
                | ((self.bus as u32) << 16)
                | ((self.device as u32) << 11)
                | ((self.function as u32) << 8)
                | offset as u32,
        )
    }

    pub const fn packed(self) -> u32 {
        ((self.bus as u32) << 8) | ((self.device as u32) << 3) | self.function as u32
    }
}
