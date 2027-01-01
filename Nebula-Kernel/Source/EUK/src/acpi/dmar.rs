//! ACPI DMAR table parsing for bounded Intel VT-d remapping discovery.
//!
//! This module records firmware-described remapping hardware, device scopes and
//! reserved-memory regions only. It does not map remapping registers, enable
//! translation, create page tables, authorize DMA, or enable PCI bus mastering.
use super::{
    AcpiError, PhysReader, Rsdp, SDT_HEADER_LEN, find_table, find_table_bios, le16, le64,
    validate_table,
};

pub const DMAR_SIGNATURE: [u8; 4] = *b"DMAR";
pub const MAX_DRHD_UNITS: usize = 32;
pub const MAX_RMRR_REGIONS: usize = 32;
pub const MAX_DEVICE_SCOPES: usize = 64;
pub const MAX_SCOPE_PATH_ELEMENTS: usize = 256;
const FIXED_LEN: usize = SDT_HEADER_LEN + 12;
const DRHD_FIXED_LEN: usize = 16;
const RMRR_FIXED_LEN: usize = 24;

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
    /// Firmware-provided inclusive limit, retained without rounding or reinterpretation.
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
pub enum ScopeOwner {
    Drhd,
    Rmrr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciPathElement {
    pub device: u8,
    pub function: u8,
}

impl PciPathElement {
    pub const EMPTY: Self = Self {
        device: 0,
        function: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceScope {
    pub owner: ScopeOwner,
    pub owner_index: u8,
    pub scope_type: u8,
    pub enumeration_id: u8,
    pub start_bus: u8,
    pub path_start: u16,
    pub path_count: u8,
}

impl DeviceScope {
    pub const EMPTY: Self = Self {
        owner: ScopeOwner::Drhd,
        owner_index: 0,
        scope_type: 0,
        enumeration_id: 0,
        start_bus: 0,
        path_start: 0,
        path_count: 0,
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
    pub scopes: [DeviceScope; MAX_DEVICE_SCOPES],
    pub scope_count: usize,
    pub scope_paths: [PciPathElement; MAX_SCOPE_PATH_ELEMENTS],
    pub scope_path_count: usize,
    pub unsupported_structures: u32,
}

impl Dmar {
    pub fn drhd_units(&self) -> &[DrhdUnit] {
        &self.drhd[..self.drhd_count]
    }

    pub fn reserved_regions(&self) -> &[RmrrRegion] {
        &self.rmrr[..self.rmrr_count]
    }

    pub fn device_scopes(&self) -> &[DeviceScope] {
        &self.scopes[..self.scope_count]
    }

    pub fn scope_path(&self, scope: DeviceScope) -> Option<&[PciPathElement]> {
        if !self.device_scopes().contains(&scope) {
            return None;
        }
        let start = usize::from(scope.path_start);
        let end = start.checked_add(usize::from(scope.path_count))?;
        if end > self.scope_path_count {
            return None;
        }
        Some(&self.scope_paths[start..end])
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

fn parse_device_scopes<R: PhysReader + ?Sized>(
    reader: &R,
    structure_phys: u64,
    structure_len: usize,
    scopes_offset: usize,
    owner: ScopeOwner,
    owner_index: usize,
    result: &mut Dmar,
) -> Result<(), AcpiError> {
    let mut offset = scopes_offset;
    let mut header = [0u8; 6];

    while offset < structure_len {
        let remaining = structure_len - offset;
        if remaining < header.len() {
            return Err(AcpiError::Truncated);
        }
        let scope_phys = structure_phys
            .checked_add(offset as u64)
            .ok_or(AcpiError::InvalidAddress)?;
        reader
            .read(scope_phys, &mut header)
            .map_err(|_| AcpiError::Unreadable(scope_phys))?;

        let scope_len = header[1] as usize;
        if scope_len < header.len() || scope_len > remaining || (scope_len - 6) % 2 != 0 {
            return Err(AcpiError::Malformed);
        }
        if header[0] == 0 || le16(&header, 2) != 0 {
            return Err(AcpiError::Malformed);
        }

        let path_count = (scope_len - header.len()) / 2;
        if path_count == 0 || path_count > u8::MAX as usize {
            return Err(AcpiError::Malformed);
        }
        if result.scope_count == MAX_DEVICE_SCOPES
            || result.scope_path_count + path_count > MAX_SCOPE_PATH_ELEMENTS
        {
            return Err(AcpiError::TooMany);
        }

        let path_start = result.scope_path_count;
        let mut path_bytes = [0u8; 2];
        for index in 0..path_count {
            let path_phys = scope_phys
                .checked_add((header.len() + index * 2) as u64)
                .ok_or(AcpiError::InvalidAddress)?;
            reader
                .read(path_phys, &mut path_bytes)
                .map_err(|_| AcpiError::Unreadable(path_phys))?;
            if path_bytes[0] > 31 || path_bytes[1] > 7 {
                return Err(AcpiError::Malformed);
            }
            result.scope_paths[result.scope_path_count] = PciPathElement {
                device: path_bytes[0],
                function: path_bytes[1],
            };
            result.scope_path_count += 1;
        }

        result.scopes[result.scope_count] = DeviceScope {
            owner,
            owner_index: u8::try_from(owner_index).map_err(|_| AcpiError::TooMany)?,
            scope_type: header[0],
            enumeration_id: header[4],
            start_bus: header[5],
            path_start: u16::try_from(path_start).map_err(|_| AcpiError::TooMany)?,
            path_count: path_count as u8,
        };
        result.scope_count += 1;
        offset += scope_len;
    }

    Ok(())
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

    let fixed_phys = physical
        .checked_add(SDT_HEADER_LEN as u64)
        .ok_or(AcpiError::InvalidAddress)?;
    let mut fixed = [0u8; 12];
    reader
        .read(fixed_phys, &mut fixed)
        .map_err(|_| AcpiError::Unreadable(fixed_phys))?;
    let host_address_width = fixed[0];
    let flags = fixed[1];
    // DMAR flags: interrupt remapping, x2APIC opt-out and platform opt-in.
    if host_address_width > 63 || flags & !0x07 != 0 || fixed[2..].iter().any(|byte| *byte != 0) {
        return Err(AcpiError::Malformed);
    }

    let mut result = Dmar {
        host_address_width,
        flags,
        drhd: [DrhdUnit::EMPTY; MAX_DRHD_UNITS],
        drhd_count: 0,
        rmrr: [RmrrRegion::EMPTY; MAX_RMRR_REGIONS],
        rmrr_count: 0,
        scopes: [DeviceScope::EMPTY; MAX_DEVICE_SCOPES],
        scope_count: 0,
        scope_paths: [PciPathElement::EMPTY; MAX_SCOPE_PATH_ELEMENTS],
        scope_path_count: 0,
        unsupported_structures: 0,
    };

    let mut offset = FIXED_LEN;
    let mut entry_header = [0u8; 4];
    while offset < total {
        if total - offset < entry_header.len() {
            return Err(AcpiError::Truncated);
        }
        let entry_phys = physical
            .checked_add(offset as u64)
            .ok_or(AcpiError::InvalidAddress)?;
        reader
            .read(entry_phys, &mut entry_header)
            .map_err(|_| AcpiError::Unreadable(entry_phys))?;
        let kind = le16(&entry_header, 0);
        let length = le16(&entry_header, 2) as usize;
        if length < entry_header.len() {
            return Err(AcpiError::Malformed);
        }
        if length > total - offset {
            return Err(AcpiError::Truncated);
        }

        match kind {
            0 => {
                if length < DRHD_FIXED_LEN {
                    return Err(AcpiError::Malformed);
                }
                let mut entry = [0u8; DRHD_FIXED_LEN];
                reader
                    .read(entry_phys, &mut entry)
                    .map_err(|_| AcpiError::Unreadable(entry_phys))?;
                if entry[4] & !1 != 0 || entry[5] != 0 {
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
                let index = result.drhd_count;
                result.drhd[index] = unit;
                result.drhd_count += 1;
                parse_device_scopes(
                    reader,
                    entry_phys,
                    length,
                    DRHD_FIXED_LEN,
                    ScopeOwner::Drhd,
                    index,
                    &mut result,
                )?;
            }
            1 => {
                if length < RMRR_FIXED_LEN {
                    return Err(AcpiError::Malformed);
                }
                let mut entry = [0u8; RMRR_FIXED_LEN];
                reader
                    .read(entry_phys, &mut entry)
                    .map_err(|_| AcpiError::Unreadable(entry_phys))?;
                if le16(&entry, 4) != 0 {
                    return Err(AcpiError::Malformed);
                }
                let region = RmrrRegion {
                    segment: le16(&entry, 6),
                    base: le64(&entry, 8),
                    limit: le64(&entry, 16),
                };
                // The limit is inclusive. (limit - base + 1) must be page-sized.
                if region.base & 0xfff != 0
                    || region.limit <= region.base
                    || (region.limit - region.base) & 0xfff != 0xfff
                {
                    return Err(AcpiError::InvalidAddress);
                }
                if result.rmrr_count == MAX_RMRR_REGIONS {
                    return Err(AcpiError::TooMany);
                }
                let index = result.rmrr_count;
                result.rmrr[index] = region;
                result.rmrr_count += 1;
                parse_device_scopes(
                    reader,
                    entry_phys,
                    length,
                    RMRR_FIXED_LEN,
                    ScopeOwner::Rmrr,
                    index,
                    &mut result,
                )?;
            }
            _ => {
                result.unsupported_structures = result.unsupported_structures.saturating_add(1);
            }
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

    fn table(structures: &[u8], flags: u8) -> std::vec::Vec<u8> {
        let mut body = std::vec::Vec::from([47u8, flags, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        body.extend_from_slice(structures);
        let mut bytes = sdt(&DMAR_SIGNATURE, 1, &body);
        let length = bytes.len();
        fix_checksum(&mut bytes, 9, length);
        bytes
    }

    #[test]
    fn parses_drhd_rmrr_and_device_scope_without_claiming_hardware() {
        let mut structures = std::vec::Vec::new();
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&24u16.to_le_bytes());
        structures.extend_from_slice(&[1, 0]);
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0xfed9_0000u64.to_le_bytes());
        structures.extend_from_slice(&[1, 8, 0, 0, 0, 0, 3, 0]);

        structures.extend_from_slice(&1u16.to_le_bytes());
        structures.extend_from_slice(&24u16.to_le_bytes());
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&2u16.to_le_bytes());
        structures.extend_from_slice(&0x1000u64.to_le_bytes());
        structures.extend_from_slice(&0x9fffu64.to_le_bytes());

        let bytes = table(&structures, 0x07);
        let mut memory = FakeMem::default();
        memory.put(0x1000, &bytes);
        let parsed = parse_dmar(&memory, 0x1000).unwrap();
        assert_eq!(parsed.host_address_width, 47);
        assert_eq!(parsed.flags, 0x07);
        assert_eq!(parsed.drhd_count, 1);
        assert!(parsed.drhd_units()[0].include_all());
        assert_eq!(parsed.drhd_units()[0].register_base, 0xfed9_0000);
        assert_eq!(parsed.reserved_regions()[0].segment, 2);
        assert_eq!(parsed.reserved_regions()[0].base, 0x1000);
        assert_eq!(parsed.reserved_regions()[0].limit, 0x9fff);
        assert_eq!(parsed.scope_count, 1);
        let scope = parsed.device_scopes()[0];
        assert_eq!(scope.owner, ScopeOwner::Drhd);
        assert_eq!(scope.scope_type, 1);
        assert_eq!(
            parsed.scope_path(scope).unwrap(),
            &[PciPathElement {
                device: 3,
                function: 0
            }]
        );
        let forged = DeviceScope {
            path_start: u16::MAX,
            path_count: u8::MAX,
            ..scope
        };
        assert_eq!(parsed.scope_path(forged), None);
    }

    #[test]
    fn accepts_empty_device_scope_lists_and_rejects_bad_lengths() {
        let mut structures = std::vec::Vec::new();
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&16u16.to_le_bytes());
        structures.extend_from_slice(&[0, 0]);
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0xfed9_0000u64.to_le_bytes());

        let bytes = table(&structures, 0);
        let mut memory = FakeMem::default();
        memory.put(0x2000, &bytes);
        assert_eq!(parse_dmar(&memory, 0x2000).unwrap().scope_count, 0);

        let mut short = std::vec::Vec::new();
        short.extend_from_slice(&0u16.to_le_bytes());
        short.extend_from_slice(&3u16.to_le_bytes());
        let bytes = table(&short, 0);
        memory.put(0x3000, &bytes);
        assert_eq!(parse_dmar(&memory, 0x3000), Err(AcpiError::Malformed));
    }

    #[test]
    fn rejects_bad_rmrr_alignment_and_bad_pci_paths() {
        let mut structures = std::vec::Vec::new();
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&16u16.to_le_bytes());
        structures.extend_from_slice(&[0, 0]);
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0xfed9_0000u64.to_le_bytes());
        structures.extend_from_slice(&1u16.to_le_bytes());
        structures.extend_from_slice(&24u16.to_le_bytes());
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0u16.to_le_bytes());
        structures.extend_from_slice(&0x1001u64.to_le_bytes());
        structures.extend_from_slice(&0x9fffu64.to_le_bytes());
        let bytes = table(&structures, 0);
        let mut memory = FakeMem::default();
        memory.put(0x4000, &bytes);
        assert_eq!(parse_dmar(&memory, 0x4000), Err(AcpiError::InvalidAddress));

        let mut bad_path = std::vec::Vec::new();
        bad_path.extend_from_slice(&0u16.to_le_bytes());
        bad_path.extend_from_slice(&24u16.to_le_bytes());
        bad_path.extend_from_slice(&[0, 0]);
        bad_path.extend_from_slice(&0u16.to_le_bytes());
        bad_path.extend_from_slice(&0xfed9_0000u64.to_le_bytes());
        bad_path.extend_from_slice(&[1, 8, 0, 0, 0, 0, 32, 0]);
        let bytes = table(&bad_path, 0);
        memory.put(0x5000, &bytes);
        assert_eq!(parse_dmar(&memory, 0x5000), Err(AcpiError::Malformed));
    }
}
