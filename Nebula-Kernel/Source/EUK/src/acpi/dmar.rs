//! ACPI DMAR table parsing for bounded Intel VT-d remapping discovery.
//!
//! This module records firmware-described remapping hardware and reserved-memory
//! regions only. It does not map remapping registers, enable translation, create
//! page tables, authorize DMA, or enable PCI bus mastering.
use super::{
    AcpiError, PhysReader, Rsdp, SDT_HEADER_LEN, find_table, find_table_bios, le16, le32, le64,
    validate_table,
};

pub const DMAR_SIGNATURE: [u8; 4] = *b"DMAR";
pub const MAX_DRHD_UNITS: usize = 32;
pub const MAX_RMRR_REGIONS: usize = 32;
const FIXED_LEN: usize = SDT_HEADER_LEN + 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrhdUnit {
    pub flags: u8,
    pub segment: u16,
    pub register_base: u64,
}

impl DrhdUnit {
    pub const EMPTY: Self = Self {
        flags: 0,
        segment: 0,
        register_base: 0,
    };
    pub const fn include_all(self) -> bool {
        self.flags & 1 != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmrrRegion {
    pub segment: u16,
    pub base: u64,
    /// Firmware-provided inclusive limit; retained without rounding or reinterpretation.
    pub limit: u64,
}

impl RmrrRegion {
    pub const EMPTY: Self = Self {
        segment: 0,
        base: 0,
        limit: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dmar {
    pub host_address_width: u8,
    pub flags: u8,
    pub drhd: [DrhdUnit; MAX_DRHD_UNITS],
    pub drhd_count: usize,
    pub rmrr: [RmrrRegion; MAX_RMRR_REGIONS],
    pub rmrr_count: usize,
    pub unsupported_structures: u32,
}

impl Dmar {
    pub fn drhd_units(&self) -> &[DrhdUnit] {
        &self.drhd[..self.drhd_count]
    }
    pub fn reserved_regions(&self) -> &[RmrrRegion] {
        &self.rmrr[..self.rmrr_count]
    }
}

/// Finds and parses DMAR using an already validated RSDP.
pub fn discover<R: PhysReader + ?Sized>(reader: &R, rsdp: &Rsdp) -> Result<Dmar, AcpiError> {
    let (physical, _) = find_table(reader, rsdp, DMAR_SIGNATURE)?;
    parse_dmar(reader, physical)
}

/// Legacy BIOS RSDP search followed by DMAR discovery.
pub fn discover_bios<R: PhysReader + ?Sized>(reader: &R) -> Result<Dmar, AcpiError> {
    let (physical, _) = find_table_bios(reader, DMAR_SIGNATURE)?;
    parse_dmar(reader, physical)
}

/// Parses and validates the DMAR table at a physical address.
pub fn parse_dmar<R: PhysReader + ?Sized>(reader: &R, physical: u64) -> Result<Dmar, AcpiError> {
    let header = validate_table(reader, physical)?;
    if header.signature != DMAR_SIGNATURE {
        return Err(AcpiError::BadSignature);
    }
    let total = header.length as usize;
    if total < FIXED_LEN {
        return Err(AcpiError::BadLength);
    }

    let mut fixed = [0u8; 12];
    reader
        .read(
            physical
                .checked_add(SDT_HEADER_LEN as u64)
                .ok_or(AcpiError::InvalidAddress)?,
            &mut fixed,
        )
        .map_err(|_| AcpiError::Unreadable(physical + SDT_HEADER_LEN as u64))?;
    let host_address_width = fixed[0];
    let flags = fixed[1];
    if host_address_width > 63 || flags & !1 != 0 || fixed[2..].iter().any(|byte| *byte != 0) {
        return Err(AcpiError::Malformed);
    }

    let mut result = Dmar {
        host_address_width,
        flags,
        drhd: [DrhdUnit::EMPTY; MAX_DRHD_UNITS],
        drhd_count: 0,
        rmrr: [RmrrRegion::EMPTY; MAX_RMRR_REGIONS],
        rmrr_count: 0,
        unsupported_structures: 0,
    };

    let mut offset = FIXED_LEN;
    let mut entry = [0u8; 24];
    while offset < total {
        if total - offset < 4 {
            return Err(AcpiError::Truncated);
        }
        let entry_phys = physical
            .checked_add(offset as u64)
            .ok_or(AcpiError::InvalidAddress)?;
        reader
            .read(entry_phys, &mut entry[..4])
            .map_err(|_| AcpiError::Unreadable(entry_phys))?;
        let kind = le16(&entry, 0);
        let length = le16(&entry, 2) as usize;
        if length < 4 {
            return Err(AcpiError::Malformed);
        }
        if length > total - offset {
            return Err(AcpiError::Truncated);
        }
        if length > entry.len() {
            // Unknown structures may be larger; skip them by their checked length.
            if kind <= 1 {
                return Err(AcpiError::Malformed);
            }
            result.unsupported_structures = result.unsupported_structures.saturating_add(1);
            offset += length;
            continue;
        }
        reader
            .read(entry_phys, &mut entry[..length])
            .map_err(|_| AcpiError::Unreadable(entry_phys))?;
        match kind {
            0 => {
                if length != 16 || entry[4] & !1 != 0 || entry[5] != 0 {
                    return Err(AcpiError::Malformed);
                }
                let unit = DrhdUnit {
                    flags: entry[4],
                    segment: le16(&entry, 6),
                    register_base: le64(&entry, 8),
                };
                if unit.register_base == 0 || unit.register_base & 0xfff != 0 {
                    return Err(AcpiError::InvalidAddress);
                }
                if result.drhd_count == MAX_DRHD_UNITS {
                    return Err(AcpiError::TooMany);
                }
                if result.drhd_units().iter().any(|old| {
                    old.segment == unit.segment && old.register_base == unit.register_base
                }) {
                    return Err(AcpiError::Malformed);
                }
                result.drhd[result.drhd_count] = unit;
                result.drhd_count += 1;
            }
            1 => {
                if length != 24 || le16(&entry, 6) != 0 {
                    return Err(AcpiError::Malformed);
                }
                let region = RmrrRegion {
                    segment: le16(&entry, 4),
                    base: le64(&entry, 8),
                    limit: le64(&entry, 16),
                };
                if region.base == 0
                    || region.base & 0xfff != 0
                    || region.limit & 0xfff != 0
                    || region.base > region.limit
                {
                    return Err(AcpiError::InvalidAddress);
                }
                if result.rmrr_count == MAX_RMRR_REGIONS {
                    return Err(AcpiError::TooMany);
                }
                result.rmrr[result.rmrr_count] = region;
                result.rmrr_count += 1;
            }
            _ => result.unsupported_structures = result.unsupported_structures.saturating_add(1),
        }
        offset += length;
    }
    if result.drhd_count == 0 {
        return Err(AcpiError::NotFound);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acpi::testutil::{FakeMem, fix_checksum, sdt};

    fn table(structures: &[u8]) -> std::vec::Vec<u8> {
        let mut body = std::vec::Vec::from([47u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        body.extend_from_slice(structures);
        let mut bytes = sdt(&DMAR_SIGNATURE, 1, &body);
        let length = bytes.len();
        fix_checksum(&mut bytes, 9, length);
        bytes
    }

    #[test]
    fn parses_drhd_and_rmrr_without_claiming_hardware() {
        let mut structures = std::vec::Vec::new();
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&16u16.to_le_bytes());
        structures.extend_from_slice(&[1, 0]);
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0xfed9_0000u64.to_le_bytes());
        structures.extend_from_slice(&1u16.to_le_bytes());
        structures.extend_from_slice(&24u16.to_le_bytes());
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0x1000u64.to_le_bytes());
        structures.extend_from_slice(&0x9000_u64.to_le_bytes());

        let bytes = table(&structures);
        let mut memory = FakeMem::default();
        memory.put(0x1000, &bytes);
        let parsed = parse_dmar(&memory, 0x1000).unwrap();
        assert_eq!(parsed.host_address_width, 47);
        assert_eq!(parsed.drhd_count, 1);
        assert!(parsed.drhd_units()[0].include_all());
        assert_eq!(parsed.drhd_units()[0].register_base, 0xfed9_0000);
        assert_eq!(parsed.reserved_regions()[0].base, 0x1000);
        assert_eq!(parsed.reserved_regions()[0].limit, 0x9fff);
    }

    #[test]
    fn rejects_bad_structure_lengths_and_addresses() {
        let mut short = std::vec::Vec::new();
        short.extend_from_slice(&0u16.to_le_bytes());
        short.extend_from_slice(&3u16.to_le_bytes());
        let bytes = table(&short);
        let mut memory = FakeMem::default();
        memory.put(0x2000, &bytes);
        assert_eq!(parse_dmar(&memory, 0x2000), Err(AcpiError::Malformed));

        let mut bad_address = std::vec::Vec::new();
        bad_address.extend_from_slice(&0u16.to_le_bytes());
        bad_address.extend_from_slice(&16u16.to_le_bytes());
        bad_address.extend_from_slice(&[0, 0]);
        bad_address.extend_from_slice(&0u16.to_le_bytes());
        bad_address.extend_from_slice(&0xfed9_0001u64.to_le_bytes());
        let bytes = table(&bad_address);
        let mut memory = FakeMem::default();
        memory.put(0x3000, &bytes);
        assert_eq!(parse_dmar(&memory, 0x3000), Err(AcpiError::InvalidAddress));
    }
}
