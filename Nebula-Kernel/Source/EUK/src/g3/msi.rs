//! Pure MSI capability decoder; it does not configure or enable MSI.
use super::{bdf::Bdf, config::{read_u16, read_u8, ConfigRead}, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsiInfo {
    pub offset: u8,
    pub is_64bit: bool,
    pub per_vector_masking: bool,
    pub max_vectors: u16,
    pub configured_vectors: u16,
    pub enabled: bool,
}

pub fn decode<C: ConfigRead>(c: &mut C, b: Bdf, offset: u8) -> Result<MsiInfo> {
    if offset < 0x40 || offset > 0xf8 || offset & 3 != 0 {
        return Err(Error::MalformedMsi);
    }
    if read_u8(c, b, offset as u16)? != 0x05 {
        return Err(Error::MissingCapability);
    }

    let control = read_u16(c, b, offset as u16 + 2)?;
    let multiple_message_capable = ((control >> 1) & 0x7) as u32;
    let multiple_message_enable = ((control >> 4) & 0x7) as u32;
    if multiple_message_capable > 5 || multiple_message_enable > multiple_message_capable {
        return Err(Error::MalformedMsi);
    }
    let is_64bit = control & (1 << 7) != 0;
    let per_vector_masking = control & (1 << 8) != 0;
    let max_vectors = 1u16
        .checked_shl(multiple_message_capable)
        .ok_or(Error::MalformedMsi)?;
    let configured_vectors = 1u16
        .checked_shl(multiple_message_enable)
        .ok_or(Error::MalformedMsi)?;
    let address_length = if is_64bit { 8u16 } else { 4u16 };
    let mask_length = if per_vector_masking { 8u16 } else { 0u16 };
    let capability_length = 4u16 + address_length + 2u16 + mask_length;
    if (offset as u16).checked_add(capability_length).is_none_or(|end| end > 256) {
        return Err(Error::MalformedMsi);
    }

    Ok(MsiInfo {
        offset,
        is_64bit,
        per_vector_masking,
        max_vectors,
        configured_vectors,
        enabled: control & 1 != 0,
    })
}
