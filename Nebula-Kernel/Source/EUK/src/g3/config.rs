//! Read-only config-space abstraction. No write method is intentionally exposed.
use super::{bdf::Bdf, Error, Result};

pub trait ConfigRead {
    fn read32(&mut self, bdf: Bdf, offset: u16) -> Result<u32>;
}

pub fn read_u16<C: ConfigRead>(c: &mut C, b: Bdf, o: u16) -> Result<u16> {
    if o >= 256 || o & 1 != 0 {
        return Err(Error::InvalidOffset);
    }
    let d = c.read32(b, o & !3)?;
    Ok(if o & 2 == 0 { d as u16 } else { (d >> 16) as u16 })
}

pub fn read_u8<C: ConfigRead>(c: &mut C, b: Bdf, o: u16) -> Result<u8> {
    if o >= 256 {
        return Err(Error::InvalidOffset);
    }
    let d = c.read32(b, o & !3)?;
    Ok((d >> ((o & 3) * 8)) as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderInfo {
    pub vendor_id: u16,
    pub device_id: u16,
    pub programming_interface: u8,
    pub subclass: u8,
    pub class_code: u8,
    pub header_type: u8,
    pub multifunction: bool,
    pub subsystem_vendor_id: u16,
    pub subsystem_id: u16,
}

pub fn read_header<C: ConfigRead>(c: &mut C, b: Bdf) -> Result<HeaderInfo> {
    let id = c.read32(b, 0)?;
    let class = c.read32(b, 8)?;
    let raw_header = read_u8(c, b, 0x0e)?;
    let header_type = raw_header & 0x7f;

    // Subsystem IDs are defined at 0x2c only for type-0 endpoints. Do not
    // interpret bridge bus-number registers as subsystem identifiers.
    let (subsystem_vendor_id, subsystem_id) = if header_type == 0 {
        (read_u16(c, b, 0x2c)?, read_u16(c, b, 0x2e)?)
    } else {
        (u16::MAX, u16::MAX)
    };

    Ok(HeaderInfo {
        vendor_id: id as u16,
        device_id: (id >> 16) as u16,
        programming_interface: (class >> 8) as u8,
        subclass: (class >> 16) as u8,
        class_code: (class >> 24) as u8,
        header_type,
        multifunction: raw_header & 0x80 != 0,
        subsystem_vendor_id,
        subsystem_id,
    })
}

/// Reuses G1's checked mechanism-1 adapter; no second port-I/O implementation is introduced.
impl<P: crate::pci::ConfigPortAccess> ConfigRead for crate::pci::ConfigMechanism1<P> {
    fn read32(&mut self, bdf: Bdf, offset: u16) -> Result<u32> {
        if bdf.segment != 0 {
            return Err(Error::InvalidBdf);
        }
        self.read_dword(bdf.bus, bdf.device, bdf.function, offset)
            .map_err(|_| Error::ConfigRead)
    }
}
