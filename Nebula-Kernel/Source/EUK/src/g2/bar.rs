//! Pure BAR mask decoding and validation; no configuration-space writes occur here.
use crate::pci::{BarInfo, BarKind, PciFunction};
use super::resource::{AddressSpace, ResourceError, ResourceRange};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarError {
    InvalidIndex, MissingUpperDword, UnexpectedUpperDword, ReservedType,
    EmptyMask, NonPowerOfTwoSize, MisalignedBase, Overflow, TypeMismatch,
    Resource(ResourceError),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarResource {
    pub index: u8,
    pub info: BarInfo,
    pub size: u64,
    pub range: ResourceRange,
}

/// Decode a BAR and its sizing mask supplied by a separately controlled probe backend.
/// This routine itself is pure: it never writes a PCI register.
pub fn decode_sized_bar(
    index: u8, low: u32, high: Option<u32>, mask_low: u32, mask_high: Option<u32>,
) -> Result<Option<BarResource>, BarError> {
    if index >= 6 { return Err(BarError::InvalidIndex); }
    if low == 0 { return Ok(None); }
    if low == u32::MAX { return Err(BarError::ReservedType); }
    let (base, mask, kind, prefetchable, space) = if low & 1 != 0 {
        if low & 2 != 0 { return Err(BarError::ReservedType); }
        if high.is_some() || mask_high.is_some() { return Err(BarError::UnexpectedUpperDword); }
        (u64::from(low & !3), u64::from(mask_low & !3), BarKind::IoPort, false, AddressSpace::IoPort)
    } else {
        let ty = (low >> 1) & 3;
        let prefetch = low & 8 != 0;
        match ty {
            0 => {
                if high.is_some() || mask_high.is_some() { return Err(BarError::UnexpectedUpperDword); }
                (u64::from(low & !0xf), u64::from(mask_low & !0xf), BarKind::Memory32, prefetch, AddressSpace::Mmio)
            }
            1 => {
                if high.is_some() || mask_high.is_some() { return Err(BarError::UnexpectedUpperDword); }
                (u64::from(low & 0x000f_fff0), u64::from(mask_low & 0x000f_fff0), BarKind::MemoryBelow1M, prefetch, AddressSpace::Mmio)
            }
            2 => {
                let hi = high.ok_or(BarError::MissingUpperDword)?;
                let mh = mask_high.ok_or(BarError::MissingUpperDword)?;
                ((u64::from(hi) << 32) | u64::from(low & !0xf),
                 (u64::from(mh) << 32) | u64::from(mask_low & !0xf),
                 BarKind::Memory64, prefetch, AddressSpace::Mmio)
            }
            _ => return Err(BarError::ReservedType),
        }
    };
    if base == 0 { return Ok(None); }
    if kind == BarKind::Memory64 && index == 5 { return Err(BarError::MissingUpperDword); }
    if mask == 0 { return Err(BarError::EmptyMask); }
    let size = match kind {
        BarKind::Memory64 => (!mask).checked_add(1).ok_or(BarError::Overflow)?,
        BarKind::MemoryBelow1M => u64::from((!(mask as u32) & 0x000f_ffff).wrapping_add(1)),
        _ => u64::from((!(mask as u32)).wrapping_add(1)),
    };
    if !size.is_power_of_two() { return Err(BarError::NonPowerOfTwoSize); }
    if base & (size - 1) != 0 { return Err(BarError::MisalignedBase); }
    let range = ResourceRange::new(space, base, size).map_err(BarError::Resource)?;
    let info = BarInfo { base, kind, prefetchable };
    Ok(Some(BarResource { index, info, size, range }))
}


/// Read-only BAR view from G1's inventory. Size remains unknown until a separately
/// authorized reversible probe supplies masks; discovery never guesses resource lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InspectedBar { pub index: u8, pub base: u64, pub kind: BarKind, pub prefetchable: bool, pub address_space: AddressSpace }
pub fn inspect_function(function: &PciFunction) -> [Option<InspectedBar>; 6] {
    let mut result = [None; 6];
    for (index, bar) in function.bars.iter().enumerate() {
        if let Some(info) = bar {
            result[index] = Some(InspectedBar { index: index as u8, base: info.base, kind: info.kind,
                prefetchable: info.prefetchable,
                address_space: if info.kind == BarKind::IoPort { AddressSpace::IoPort } else { AddressSpace::Mmio } });
        }
    }
    result
}
/// Confirms that a caller-supplied sized resource agrees with its decoded BAR metadata.
pub fn validate_sized_resource(bar: BarResource) -> Result<ResourceRange, BarError> {
    if bar.size == 0 || bar.range.start != bar.info.base || bar.range.len() != bar.size || bar.range.validate().is_err() {
        return Err(BarError::Overflow);
    }
    Ok(bar.range)
}
