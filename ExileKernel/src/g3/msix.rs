//! MSI-X table/PBA geometry validation against already-sized G2 BARs; no MMIO access.
use super::{bdf::Bdf, config::{read_u16, read_u8, ConfigRead}, Error, Result};
use crate::g2::{bar::{validate_sized_resource, BarResource}, resource::AddressSpace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsixInfo {
    pub offset: u8,
    pub table_size: u16,
    pub table_bar: u8,
    pub table_offset: u32,
    pub pba_bar: u8,
    pub pba_offset: u32,
    pub enabled: bool,
    pub function_masked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub bar: u8,
    pub offset: u64,
    pub length: u64,
}

pub fn decode<C: ConfigRead>(c: &mut C, b: Bdf, offset: u8) -> Result<MsixInfo> {
    if offset < 0x40 || offset > 0xf4 || offset & 3 != 0 {
        return Err(Error::MalformedMsix);
    }
    if read_u8(c, b, offset as u16)? != 0x11 {
        return Err(Error::MissingCapability);
    }

    let control = read_u16(c, b, offset as u16 + 2)?;
    let table = c.read32(b, offset as u16 + 4)?;
    let pba = c.read32(b, offset as u16 + 8)?;
    let table_bar = (table & 7) as u8;
    let pba_bar = (pba & 7) as u8;
    if table_bar >= 6 || pba_bar >= 6 {
        return Err(Error::InvalidBar);
    }

    Ok(MsixInfo {
        offset,
        table_size: (control & 0x07ff) + 1,
        table_bar,
        table_offset: table & !7,
        pba_bar,
        pba_offset: pba & !7,
        enabled: control & (1 << 15) != 0,
        function_masked: control & (1 << 14) != 0,
    })
}

pub fn regions(
    info: MsixInfo,
    bars: &[Option<BarResource>; 6],
) -> Result<(Region, Region)> {
    if info.table_size == 0 || info.table_bar >= 6 || info.pba_bar >= 6 {
        return Err(Error::InvalidBar);
    }

    let table_length = u64::from(info.table_size)
        .checked_mul(16)
        .ok_or(Error::GeometryOverflow)?;
    let pba_length = u64::from(info.table_size)
        .checked_add(63)
        .ok_or(Error::GeometryOverflow)?
        / 64
        * 8;

    let table = Region {
        bar: info.table_bar,
        offset: u64::from(info.table_offset),
        length: table_length,
    };
    let pba = Region {
        bar: info.pba_bar,
        offset: u64::from(info.pba_offset),
        length: pba_length,
    };

    validate_region(table, bars)?;
    validate_region(pba, bars)?;

    if table.bar == pba.bar {
        let table_end = table.offset.checked_add(table.length).ok_or(Error::GeometryOverflow)?;
        let pba_end = pba.offset.checked_add(pba.length).ok_or(Error::GeometryOverflow)?;
        if table.offset < pba_end && pba.offset < table_end {
            return Err(Error::GeometryOverlap);
        }
    }

    Ok((table, pba))
}

fn validate_region(region: Region, bars: &[Option<BarResource>; 6]) -> Result<()> {
    let bar = bars[region.bar as usize].ok_or(Error::InvalidBar)?;
    if bar.index != region.bar || bar.range.space != AddressSpace::Mmio {
        return Err(Error::InvalidBar);
    }
    validate_sized_resource(bar).map_err(|_| Error::GeometryOutsideBar)?;

    let end = region.offset.checked_add(region.length).ok_or(Error::GeometryOverflow)?;
    if region.length == 0 || end > bar.size {
        return Err(Error::GeometryOutsideBar);
    }
    Ok(())
}
