//! Bounded Intel VT-d register capability decoding.
//!
//! This module validates values read from an already-owned VT-d register window.
//! It deliberately does not enable translation, program root/context tables, or
//! authorize DMA. Those operations require the later translation-table and
//! invalidation implementation; callers must keep PCI bus mastering disabled.

pub const REG_VERSION: u64 = 0x00;
pub const REG_CAPABILITY: u64 = 0x08;
pub const REG_EXT_CAPABILITY: u64 = 0x10;
pub const REG_GLOBAL_COMMAND: u64 = 0x18;
pub const REG_GLOBAL_STATUS: u64 = 0x1c;
pub const REG_ROOT_TABLE_ADDRESS: u64 = 0x20;
pub const REG_CONTEXT_COMMAND: u64 = 0x28;
pub const REG_FAULT_STATUS: u64 = 0x34;
pub const REG_INVALIDATION_QUEUE_HEAD: u64 = 0x80;
pub const REG_INVALIDATION_QUEUE_TAIL: u64 = 0x88;
pub const REG_INVALIDATION_QUEUE_ADDRESS: u64 = 0x90;
pub const MIN_REGISTER_WINDOW: u64 = 0x98;
pub const PAGE_4K: u64 = 4096;

const CAP_DOMAIN_COUNT_MASK: u64 = 0x7;
const CAP_SAGAW_SHIFT: u32 = 8;
const CAP_SAGAW_MASK: u64 = 0x1f;
const CAP_MGAW_SHIFT: u32 = 16;
const CAP_MGAW_MASK: u64 = 0x3f;
const ECAP_QUEUED_INVALIDATION: u64 = 1 << 1;
const ECAP_INTERRUPT_REMAPPING: u64 = 1 << 3;
const SAGAW_4_LEVEL: u64 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtdError {
    ZeroRegisterBase,
    UnalignedRegisterBase,
    RegisterWindowTooSmall,
    InvalidVersion,
    UnsupportedAddressWidth,
    FourLevelPagingUnavailable,
    HostAddressWidthExceedsHardware,
    InvalidRequesterId,
    InvalidTableAddress,
    InvalidDomainId,
    ContextNotPresent,
    ContextAlreadyPresent,
    SegmentMismatch,
    ScopeNotFound,
    ScopeOwnerMismatch,
    TopologyMismatch,
    InvalidPageSize,
    InvalidPagePermissions,
    PageAlreadyMapped,
    PageNotMapped,
    InvalidRegisterAccess,
    RegisterIo,
    RegisterLeaseMismatch,
    MmioMapping,
    DrhdNotFound,
    AmbiguousDrhd,
    DrhdOwnershipMismatch,
    InvalidRmrrRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtdVersion {
    pub major: u8,
    pub minor: u8,
}

impl VtdVersion {
    pub const fn decode(raw: u64) -> Result<Self, VtdError> {
        let major = ((raw >> 4) & 0xf) as u8;
        let minor = (raw & 0xf) as u8;
        if major == 0 {
            return Err(VtdError::InvalidVersion);
        }
        Ok(Self { major, minor })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtdCapabilities {
    pub version: VtdVersion,
    pub domain_count: u32,
    pub max_guest_address_width: u8,
    pub supported_adjusted_widths: u8,
    pub four_level_page_tables: bool,
    pub queued_invalidation: bool,
    pub interrupt_remapping: bool,
}

impl VtdCapabilities {
    /// Decodes the architectural fields used by Nebula's initial x86-64 backend.
    /// host_address_width comes from the validated ACPI DMAR table.
    pub fn decode(
        version: u64,
        capability: u64,
        extended_capability: u64,
        host_address_width: u8,
    ) -> Result<Self, VtdError> {
        let version = VtdVersion::decode(version)?;
        let width = (((capability >> CAP_MGAW_SHIFT) & CAP_MGAW_MASK) + 1) as u8;
        if !(32..=64).contains(&width) || !(32..=64).contains(&host_address_width) {
            return Err(VtdError::UnsupportedAddressWidth);
        }
        if host_address_width > width {
            return Err(VtdError::HostAddressWidthExceedsHardware);
        }
        let sagaw = ((capability >> CAP_SAGAW_SHIFT) & CAP_SAGAW_MASK) as u8;
        let four_level = (sagaw as u64 & SAGAW_4_LEVEL) != 0;
        if !four_level {
            return Err(VtdError::FourLevelPagingUnavailable);
        }
        let nd = (capability & CAP_DOMAIN_COUNT_MASK) as u32;
        let domain_count = 1u32.checked_shl(nd + 4).ok_or(VtdError::UnsupportedAddressWidth)?;
        Ok(Self {
            version,
            domain_count,
            max_guest_address_width: width,
            supported_adjusted_widths: sagaw,
            four_level_page_tables: four_level,
            queued_invalidation: extended_capability & ECAP_QUEUED_INVALIDATION != 0,
            interrupt_remapping: extended_capability & ECAP_INTERRUPT_REMAPPING != 0,
        })
    }
}

/// Validates the firmware-provided register aperture before any MMIO access.
pub fn validate_register_window(base: u64, length: u64) -> Result<(), VtdError> {
    if base == 0 {
        return Err(VtdError::ZeroRegisterBase);
    }
    if base & (PAGE_4K - 1) != 0 {
        return Err(VtdError::UnalignedRegisterBase);
    }
    if length < MIN_REGISTER_WINDOW {
        return Err(VtdError::RegisterWindowTooSmall);
    }
    if base.checked_add(length).is_none() {
        return Err(VtdError::RegisterWindowTooSmall);
    }
    Ok(())
}

/// Returns whether a register access is wholly contained in the aperture.
pub fn register_offset_valid(offset: u64, width: u64, aperture_length: u64) -> bool {
    matches!(width, 1 | 2 | 4 | 8)
        && offset.checked_add(width).is_some_and(|end| end <= aperture_length)
        && offset & (width - 1) == 0
}


/// PCI requester identity used to select a VT-d root/context-table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequesterId {
    pub segment: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl RequesterId {
    pub fn validate(self) -> Result<Self, VtdError> {
        if self.device > 31 || self.function > 7 {
            return Err(VtdError::InvalidRequesterId);
        }
        Ok(self)
    }

    pub const fn root_index(self) -> usize { self.bus as usize }
    pub const fn context_index(self) -> usize {
        self.device as usize * 8 + self.function as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootEntry { pub low: u64, pub high: u64 }

impl RootEntry {
    pub const EMPTY: Self = Self { low: 0, high: 0 };

    pub fn present(context_table_physical: u64) -> Result<Self, VtdError> {
        validate_table_address(context_table_physical)?;
        Ok(Self { low: context_table_physical | 1, high: 0 })
    }

    pub const fn is_present(self) -> bool { self.low & 1 != 0 }
    pub const fn context_table(self) -> Option<u64> {
        if self.is_present() { Some(self.low & !0xfff) } else { None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextEntry { pub low: u64, pub high: u64 }

impl ContextEntry {
    pub const EMPTY: Self = Self { low: 0, high: 0 };

    /// Encodes a second-level translation context using four-level (48-bit) paging.
    pub fn second_level(page_table_root: u64, domain_id: u16) -> Result<Self, VtdError> {
        validate_table_address(page_table_root)?;
        if domain_id == 0 { return Err(VtdError::InvalidDomainId); }
        const TRANSLATION_TYPE_SECOND_LEVEL: u64 = 0b10 << 2;
        const ADDRESS_WIDTH_48_BIT: u64 = 0b010 << 16;
        Ok(Self {
            low: page_table_root | TRANSLATION_TYPE_SECOND_LEVEL | 1,
            high: u64::from(domain_id) | ADDRESS_WIDTH_48_BIT,
        })
    }

    pub const fn is_present(self) -> bool { self.low & 1 != 0 }
    pub const fn page_table_root(self) -> Option<u64> {
        if self.is_present() { Some(self.low & !0xfff) } else { None }
    }
    pub const fn domain_id(self) -> u16 { (self.high & 0xffff) as u16 }
}

fn validate_table_address(address: u64) -> Result<(), VtdError> {
    if address == 0 || address & (PAGE_4K - 1) != 0 || address >= (1u64 << 52) {
        return Err(VtdError::InvalidTableAddress);
    }
    Ok(())
}

/// A segment-owned VT-d root table with one entry per PCI bus.
/// Requesters from another PCI segment cannot be aliased into this table.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RootTable { segment: u16, entries: [RootEntry; 256] }

impl RootTable {
    pub const fn new(segment: u16) -> Self {
        Self { segment, entries: [RootEntry::EMPTY; 256] }
    }

    pub const fn segment(&self) -> u16 { self.segment }

    pub fn install(&mut self, requester: RequesterId, entry: RootEntry) -> Result<(), VtdError> {
        requester.validate()?;
        if requester.segment != self.segment { return Err(VtdError::SegmentMismatch); }
        if !entry.is_present() { return Err(VtdError::ContextNotPresent); }
        let slot = &mut self.entries[requester.root_index()];
        if slot.is_present() { return Err(VtdError::ContextAlreadyPresent); }
        *slot = entry;
        Ok(())
    }

    pub fn get(&self, requester: RequesterId) -> Result<RootEntry, VtdError> {
        requester.validate()?;
        if requester.segment != self.segment { return Err(VtdError::SegmentMismatch); }
        Ok(self.entries[requester.root_index()])
    }
}

/// One firmware-reserved memory range, rounded outward to 4 KiB pages.
/// The original DMAR region is inclusive; this representation is half-open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RmrrMapping { pub region_index: usize, pub physical_start: u64, pub length: u64 }

/// Bounded set of RMRR ranges explicitly associated with one PCI requester.
pub struct RequesterRmrrSet { entries: [Option<RmrrMapping>; crate::acpi::dmar::MAX_RMRR_REGIONS], len: usize }
impl RequesterRmrrSet {
    pub const fn new() -> Self { Self { entries: [None; crate::acpi::dmar::MAX_RMRR_REGIONS], len: 0 } }
    pub fn iter(&self) -> impl Iterator<Item = RmrrMapping> + '_ { self.entries[..self.len].iter().filter_map(|entry| *entry) }
    pub const fn len(&self) -> usize { self.len }
    pub const fn is_empty(&self) -> bool { self.len == 0 }
    fn push(&mut self, mapping: RmrrMapping) -> Result<(), VtdError> {
        if self.len == self.entries.len() { return Err(VtdError::InvalidRmrrRange); }
        self.entries[self.len] = Some(mapping); self.len += 1; Ok(())
    }
}

/// Finds only the RMRR regions whose DMAR device scopes resolve to requester.
/// The DMAR limit is inclusive, so the returned half-open range is rounded
/// outward to cover every reserved byte. Unassociated regions are never
/// assigned to the requester.
pub fn rmrr_mappings_for_requester<T: PciTopology>(
    dmar: &crate::acpi::dmar::Dmar, requester: RequesterId, topology: &T,
) -> Result<RequesterRmrrSet, VtdError> {
    use crate::acpi::dmar::ScopeOwner;
    requester.validate()?;
    let width = dmar.host_address_width;
    if !(32..=63).contains(&width) { return Err(VtdError::UnsupportedAddressWidth); }
    let physical_limit = 1u64 << width;
    let mut result = RequesterRmrrSet::new();
    for (index, region) in dmar.reserved_regions().iter().enumerate() {
        if region.segment != requester.segment { continue; }
        let mut associated = false;
        for scope in dmar.device_scopes().iter().copied().filter(|scope| {
            scope.owner == ScopeOwner::Rmrr && usize::from(scope.owner_index) == index && matches!(scope.scope_type, 1 | 2)
        }) {
            if resolve_device_scope(dmar, scope, ScopeOwner::Rmrr, topology)? == requester { associated = true; break; }
        }
        if !associated { continue; }
        if region.base > region.limit || region.limit >= physical_limit { return Err(VtdError::InvalidRmrrRange); }
        let start = region.base & !(PAGE_4K - 1);
        let inclusive_end = region.limit.checked_add(1).ok_or(VtdError::InvalidRmrrRange)?;
        let end = inclusive_end.checked_add(PAGE_4K - 1).ok_or(VtdError::InvalidRmrrRange)? & !(PAGE_4K - 1);
        if end <= start || end > physical_limit { return Err(VtdError::InvalidRmrrRange); }
        result.push(RmrrMapping { region_index: index, physical_start: start, length: end - start })?;
    }
    Ok(result)
}
/// Root-table state owned by one firmware-described DRHD unit.
///
/// Segment identity alone is insufficient: a platform may expose multiple
/// remapping units for the same PCI segment. This wrapper preserves the
/// selected DRHD index so a requester cannot be installed into another unit's
/// root table merely because both units serve the same segment.
pub struct DrhdRootTable {
    drhd_index: usize,
    segment: u16,
    table: RootTable,
}

impl DrhdRootTable {
    pub fn new(dmar: &crate::acpi::dmar::Dmar, drhd_index: usize) -> Result<Self, VtdError> {
        let unit = dmar.drhd_units().get(drhd_index).ok_or(VtdError::DrhdNotFound)?;
        Ok(Self { drhd_index, segment: unit.segment, table: RootTable::new(unit.segment) })
    }

    pub const fn drhd_index(&self) -> usize { self.drhd_index }
    pub const fn segment(&self) -> u16 { self.segment }

    /// Installs a root entry only when DMAR scope resolution selects this
    /// exact DRHD. The caller supplies a separately allocated context table;
    /// this method does not allocate or program hardware tables.
    pub fn install_for_requester<T: PciTopology>(
        &mut self,
        dmar: &crate::acpi::dmar::Dmar,
        requester: RequesterId,
        topology: &T,
        entry: RootEntry,
    ) -> Result<(), VtdError> {
        let selected = select_drhd_for_requester(dmar, requester, topology)?;
        if selected != self.drhd_index || requester.segment != self.segment {
            return Err(VtdError::DrhdOwnershipMismatch);
        }
        self.table.install(requester, entry)
    }

    pub fn get(&self, requester: RequesterId) -> Result<RootEntry, VtdError> {
        if requester.segment != self.segment { return Err(VtdError::SegmentMismatch); }
        self.table.get(requester)
    }
}

/// A 256-entry context table indexed by PCI device/function.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ContextTable { segment: u16, entries: [ContextEntry; 256] }

impl ContextTable {
    pub const fn new(segment: u16) -> Self { Self { segment, entries: [ContextEntry::EMPTY; 256] } }

    pub const fn segment(&self) -> u16 { self.segment }

    pub fn install(&mut self, requester: RequesterId, entry: ContextEntry) -> Result<(), VtdError> {
        requester.validate()?;
        if requester.segment != self.segment { return Err(VtdError::SegmentMismatch); }
        if !entry.is_present() { return Err(VtdError::ContextNotPresent); }
        let slot = &mut self.entries[requester.context_index()];
        if slot.is_present() { return Err(VtdError::ContextAlreadyPresent); }
        *slot = entry;
        Ok(())
    }

    pub fn get(&self, requester: RequesterId) -> Result<ContextEntry, VtdError> {
        requester.validate()?;
        if requester.segment != self.segment { return Err(VtdError::SegmentMismatch); }
        Ok(self.entries[requester.context_index()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_version_and_required_capabilities() {
        let cap = (46u64 << CAP_MGAW_SHIFT) | (SAGAW_4_LEVEL << CAP_SAGAW_SHIFT) | 2;
        let ecap = ECAP_QUEUED_INVALIDATION | ECAP_INTERRUPT_REMAPPING;
        let decoded = VtdCapabilities::decode(0x10, cap, ecap, 32).unwrap();
        assert_eq!(decoded.version, VtdVersion { major: 1, minor: 0 });
        assert_eq!(decoded.domain_count, 1 << 6);
        assert_eq!(decoded.max_guest_address_width, 47);
        assert!(decoded.four_level_page_tables);
        assert!(decoded.queued_invalidation);
        assert!(decoded.interrupt_remapping);
    }

    #[test]
    fn rejects_hardware_without_four_level_page_tables() {
        let cap = (47u64 << CAP_MGAW_SHIFT) | (1u64 << CAP_SAGAW_SHIFT);
        assert_eq!(
            VtdCapabilities::decode(0x10, cap, 0, 47),
            Err(VtdError::FourLevelPagingUnavailable)
        );
    }

    #[test]
    fn rejects_host_width_above_hardware_limit() {
        let cap = (47u64 << CAP_MGAW_SHIFT) | (SAGAW_4_LEVEL << CAP_SAGAW_SHIFT);
        assert_eq!(
            VtdCapabilities::decode(0x10, cap, 0, 48),
            Err(VtdError::HostAddressWidthExceedsHardware)
        );
    }

    #[test]
    fn validates_register_aperture_and_offsets() {
        assert_eq!(validate_register_window(0xfed9_0000, MIN_REGISTER_WINDOW), Ok(()));
        assert_eq!(validate_register_window(0, MIN_REGISTER_WINDOW), Err(VtdError::ZeroRegisterBase));
        assert_eq!(validate_register_window(0xfed9_0001, MIN_REGISTER_WINDOW), Err(VtdError::UnalignedRegisterBase));
        assert_eq!(validate_register_window(0xfed9_0000, 0x80), Err(VtdError::RegisterWindowTooSmall));
        assert!(register_offset_valid(REG_ROOT_TABLE_ADDRESS, 8, MIN_REGISTER_WINDOW));
        assert!(!register_offset_valid(MIN_REGISTER_WINDOW - 4, 8, MIN_REGISTER_WINDOW));
        assert!(!register_offset_valid(3, 8, MIN_REGISTER_WINDOW));
        assert!(!register_offset_valid(3, 3, MIN_REGISTER_WINDOW));
    }

    #[test]
    fn encodes_root_and_second_level_context_entries() {
        let root = RootEntry::present(0x2000).unwrap();
        assert!(root.is_present());
        assert_eq!(root.context_table(), Some(0x2000));

        let context = ContextEntry::second_level(0x9000, 7).unwrap();
        assert!(context.is_present());
        assert_eq!(context.page_table_root(), Some(0x9000));
        assert_eq!(context.domain_id(), 7);
        assert_eq!((context.low >> 2) & 0x3, 0b10);
        assert_eq!((context.high >> 16) & 0x7, 0b010);
    }

    #[test]
    fn root_and_context_tables_reject_cross_segment_requesters() {
        let mut root = RootTable::new(2);
        let requester = RequesterId { segment: 2, bus: 7, device: 1, function: 0 };
        let root_entry = RootEntry::present(0x4000).unwrap();
        root.install(requester, root_entry).unwrap();
        assert_eq!(root.get(requester).unwrap(), root_entry);
        let foreign = RequesterId { segment: 3, ..requester };
        assert_eq!(root.get(foreign), Err(VtdError::SegmentMismatch));
        assert_eq!(root.install(foreign, root_entry), Err(VtdError::SegmentMismatch));

        let mut context = ContextTable::new(2);
        let context_entry = ContextEntry::second_level(0x8000, 9).unwrap();
        context.install(requester, context_entry).unwrap();
        assert_eq!(context.get(foreign), Err(VtdError::SegmentMismatch));
        assert_eq!(context.install(foreign, context_entry), Err(VtdError::SegmentMismatch));
    }

    #[test]
    fn context_table_indexes_requester_and_rejects_duplicate_entries() {
        let requester = RequesterId { segment: 0, bus: 2, device: 3, function: 1 };
        assert_eq!(requester.root_index(), 2);
        assert_eq!(requester.context_index(), 25);
        let mut table = ContextTable::new(0);
        let entry = ContextEntry::second_level(0xa000, 4).unwrap();
        table.install(requester, entry).unwrap();
        assert_eq!(table.get(requester).unwrap(), entry);
        assert_eq!(table.install(requester, entry), Err(VtdError::ContextAlreadyPresent));
    }

    #[test]
    fn rejects_invalid_requesters_and_unaligned_table_addresses() {
        let invalid = RequesterId { segment: 0, bus: 0, device: 32, function: 0 };
        assert_eq!(invalid.validate(), Err(VtdError::InvalidRequesterId));
        assert_eq!(RootEntry::present(0x2001), Err(VtdError::InvalidTableAddress));
        assert_eq!(ContextEntry::second_level(0x3000, 0), Err(VtdError::InvalidDomainId));
        let mut table = ContextTable::new();
        let requester = RequesterId { segment: 0, bus: 0, device: 0, function: 0 };
        assert_eq!(table.install(requester, ContextEntry::EMPTY), Err(VtdError::ContextNotPresent));
    }

    #[test]
    fn rejects_zero_major_version_and_invalid_width() {
        assert_eq!(VtdVersion::decode(0), Err(VtdError::InvalidVersion));
        let cap = (47u64 << CAP_MGAW_SHIFT) | (SAGAW_4_LEVEL << CAP_SAGAW_SHIFT);
        assert_eq!(
            VtdCapabilities::decode(0x10, cap, 0, 31),
            Err(VtdError::UnsupportedAddressWidth)
        );
    }
}


/// Minimal PCI topology contract required to resolve an ACPI DMAR device scope.
/// Implementations must report the actual secondary bus programmed on a bridge;
/// a missing bridge or function is never guessed from the path's final element.
pub trait PciTopology {
    fn function_exists(&self, segment: u16, bus: u8, device: u8, function: u8) -> bool;
    fn bridge_secondary_bus(
        &self,
        segment: u16,
        bus: u8,
        device: u8,
        function: u8,
    ) -> Option<u8>;
}

/// Resolves one firmware-described PCI path to its effective requester ID.
/// The start bus is the bus on which the first path element is enumerated.
/// Every intermediate element must be a bridge with a known, nonzero secondary
/// bus; the final element must exist. No requester ID is inferred from a
/// truncated path or from device/function alone.
pub fn resolve_device_scope<T: PciTopology>(
    dmar: &crate::acpi::dmar::Dmar,
    scope: crate::acpi::dmar::DeviceScope,
    expected_owner: crate::acpi::dmar::ScopeOwner,
    topology: &T,
) -> Result<RequesterId, VtdError> {
    use crate::acpi::dmar::ScopeOwner;

    if scope.owner != expected_owner {
        return Err(VtdError::ScopeOwnerMismatch);
    }
    let segment = match scope.owner {
        ScopeOwner::Drhd => {
            let unit = dmar.drhd_units().get(usize::from(scope.owner_index))
                .ok_or(VtdError::ScopeNotFound)?;
            unit.segment
        }
        ScopeOwner::Rmrr => {
            let region = dmar.reserved_regions().get(usize::from(scope.owner_index))
                .ok_or(VtdError::ScopeNotFound)?;
            region.segment
        }
    };
    let path = dmar.scope_path(scope).ok_or(VtdError::ScopeNotFound)?;
    if path.is_empty() || !matches!(scope.scope_type, 1 | 2) {
        return Err(VtdError::ScopeNotFound);
    }

    let mut bus = scope.start_bus;
    for (index, element) in path.iter().enumerate() {
        if element.device > 31 || element.function > 7
            || !topology.function_exists(segment, bus, element.device, element.function)
        {
            return Err(VtdError::TopologyMismatch);
        }
        if index + 1 == path.len() {
            return Ok(RequesterId {
                segment,
                bus,
                device: element.device,
                function: element.function,
            });
        }
        let secondary = topology
            .bridge_secondary_bus(segment, bus, element.device, element.function)
            .ok_or(VtdError::TopologyMismatch)?;
        if secondary == 0 || secondary == bus {
            return Err(VtdError::TopologyMismatch);
        }
        bus = secondary;
    }
    Err(VtdError::ScopeNotFound)
}


#[cfg(test)]
mod dmar_scope_tests {
    use super::*;
    use crate::acpi::dmar::{
        DeviceScope, DrhdUnit, Dmar, PciPathElement, ScopeOwner, MAX_DEVICE_SCOPES,
        MAX_DRHD_UNITS, MAX_RMRR_REGIONS, MAX_SCOPE_PATH_ELEMENTS,
    };

    struct MockTopology {
        functions: [(u16, u8, u8, u8); 3],
        bridges: [((u16, u8, u8, u8), u8); 1],
    }

    impl PciTopology for MockTopology {
        fn function_exists(&self, segment: u16, bus: u8, device: u8, function: u8) -> bool {
            self.functions.contains(&(segment, bus, device, function))
        }

        fn bridge_secondary_bus(
            &self, segment: u16, bus: u8, device: u8, function: u8,
        ) -> Option<u8> {
            self.bridges.iter().find(|(key, _)| *key == (segment, bus, device, function))
                .map(|(_, secondary)| *secondary)
        }
    }

    fn scoped_dmar() -> (Dmar, DeviceScope) {
        let scope = DeviceScope {
            owner: ScopeOwner::Drhd,
            owner_index: 0,
            scope_type: 1,
            enumeration_id: 0,
            start_bus: 0,
            path_start: 0,
            path_count: 2,
        };
        let mut dmar = Dmar {
            host_address_width: 47,
            flags: 0,
            drhd: [DrhdUnit::EMPTY; MAX_DRHD_UNITS],
            drhd_count: 1,
            rmrr: [crate::acpi::dmar::RmrrRegion::EMPTY; MAX_RMRR_REGIONS],
            rmrr_count: 0,
            scopes: [DeviceScope::EMPTY; MAX_DEVICE_SCOPES],
            scope_count: 1,
            scope_paths: [PciPathElement::EMPTY; MAX_SCOPE_PATH_ELEMENTS],
            scope_path_count: 2,
            unsupported_structures: 0,
        };
        dmar.drhd[0] = DrhdUnit { flags: 0, segment: 4, register_base: 0xfed9_0000 };
        dmar.scopes[0] = scope;
        dmar.scope_paths[0] = PciPathElement { device: 2, function: 0 };
        dmar.scope_paths[1] = PciPathElement { device: 5, function: 1 };
        (dmar, scope)
    }

    #[test]
    fn resolves_multilevel_dmar_path_to_effective_requester() {
        let (dmar, scope) = scoped_dmar();
        let topology = MockTopology {
            functions: [(4, 0, 2, 0), (4, 3, 5, 1), (4, 0, 7, 0)],
            bridges: [((4, 0, 2, 0), 3)],
        };
        assert_eq!(
            resolve_device_scope(&dmar, scope, ScopeOwner::Drhd, &topology),
            Ok(RequesterId { segment: 4, bus: 3, device: 5, function: 1 })
        );
    }

    #[test]
    fn rejects_missing_bridge_function_or_wrong_scope_owner() {
        let (dmar, scope) = scoped_dmar();
        let missing_bridge = MockTopology {
            functions: [(4, 0, 2, 0), (4, 3, 5, 1), (4, 0, 7, 0)],
            bridges: [((4, 0, 7, 0), 3)],
        };
        assert_eq!(
            resolve_device_scope(&dmar, scope, ScopeOwner::Drhd, &missing_bridge),
            Err(VtdError::TopologyMismatch)
        );
        let valid = MockTopology {
            functions: [(4, 0, 2, 0), (4, 3, 5, 1), (4, 0, 7, 0)],
            bridges: [((4, 0, 2, 0), 3)],
        };
        assert_eq!(
            resolve_device_scope(&dmar, scope, ScopeOwner::Rmrr, &valid),
            Err(VtdError::ScopeOwnerMismatch)
        );
    }
}


/// Permissions encoded in an Intel VT-d second-level 4 KiB leaf entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtdPagePermissions {
    pub read: bool,
    pub write: bool,
}

impl VtdPagePermissions {
    pub const READ_ONLY: Self = Self { read: true, write: false };
    pub const READ_WRITE: Self = Self { read: true, write: true };

    fn bits(self) -> Result<u64, VtdError> {
        if !self.read && !self.write {
            return Err(VtdError::InvalidPagePermissions);
        }
        Ok(u64::from(self.read) | (u64::from(self.write) << 1))
    }
}

/// One 4 KiB leaf page-table page. This is a bounded construction model;
/// backing it with aligned, zeroed physical memory and linking it into a
/// four-level hierarchy is a separate hardware-allocation step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SecondLevelPage {
    entries: [u64; 512],
    guest_address_width: u8,
}

impl SecondLevelPage {
    pub const fn new(guest_address_width: u8) -> Self {
        Self { entries: [0; 512], guest_address_width }
    }

    fn page_index(iova: u64) -> Result<usize, VtdError> {
        if iova >= (1u64 << 48) {
            return Err(VtdError::InvalidPageSize);
        }
        Ok(((iova >> 12) & 0x1ff) as usize)
    }

    /// Installs one 4 KiB mapping in this leaf page. The caller selects the
    /// containing page-table level; this page covers one 2 MiB IOVA window.
    pub fn map_4k(
        &mut self,
        iova: u64,
        physical: u64,
        permissions: VtdPagePermissions,
    ) -> Result<(), VtdError> {
        if !(32..=52).contains(&self.guest_address_width)
            || physical >= (1u64 << self.guest_address_width)
            || physical & (PAGE_4K - 1) != 0
        {
            return Err(VtdError::InvalidTableAddress);
        }
        if iova & (PAGE_4K - 1) != 0 {
            return Err(VtdError::InvalidPageSize);
        }
        let index = Self::page_index(iova)?;
        let permission_bits = permissions.bits()?;
        if self.entries[index] & 3 != 0 {
            return Err(VtdError::PageAlreadyMapped);
        }
        self.entries[index] = physical | permission_bits;
        Ok(())
    }

    pub fn unmap_4k(&mut self, iova: u64) -> Result<u64, VtdError> {
        if iova & (PAGE_4K - 1) != 0 {
            return Err(VtdError::InvalidPageSize);
        }
        let index = Self::page_index(iova)?;
        let entry = self.entries[index];
        if entry & 3 == 0 {
            return Err(VtdError::PageNotMapped);
        }
        self.entries[index] = 0;
        Ok(entry & 0x000f_ffff_ffff_f000)
    }

    pub fn translate(&self, iova: u64, write: bool) -> Result<u64, VtdError> {
        let index = Self::page_index(iova)?;
        let entry = self.entries[index];
        if (write && entry & 2 == 0) || (!write && entry & 1 == 0) {
            return Err(VtdError::PageNotMapped);
        }
        Ok((entry & 0x000f_ffff_ffff_f000) | (iova & (PAGE_4K - 1)))
    }

    pub const fn entry(&self, index: usize) -> Option<u64> {
        if index < 512 { Some(self.entries[index]) } else { None }
    }
}

#[cfg(test)]
mod second_level_leaf_tests {
    use super::*;

    #[test]
    fn maps_translates_and_unmaps_4k_pages_with_permissions() {
        let mut table = SecondLevelPage::new(48);
        table.map_4k(0x1_2000, 0x8_9000, VtdPagePermissions::READ_WRITE).unwrap();
        assert_eq!(table.translate(0x1_2345, false), Ok(0x8_9345));
        assert_eq!(table.translate(0x1_2345, true), Ok(0x8_9345));
        assert_eq!(table.unmap_4k(0x1_2000), Ok(0x8_9000));
        assert_eq!(table.translate(0x1_2345, false), Err(VtdError::PageNotMapped));
    }

    #[test]
    fn enforces_read_only_and_rejects_duplicate_or_invalid_mappings() {
        let mut table = SecondLevelPage::new(48);
        table.map_4k(0x4000, 0x9000, VtdPagePermissions::READ_ONLY).unwrap();
        assert_eq!(table.translate(0x4001, true), Err(VtdError::PageNotMapped));
        assert_eq!(table.map_4k(0x4000, 0xa000, VtdPagePermissions::READ_WRITE), Err(VtdError::PageAlreadyMapped));
        assert_eq!(table.map_4k(0x5001, 0xb000, VtdPagePermissions::READ_WRITE), Err(VtdError::InvalidPageSize));
        assert_eq!(table.map_4k(0x6000, 0xc000, VtdPagePermissions { read: false, write: false }), Err(VtdError::InvalidPagePermissions));
        assert_eq!(table.map_4k(0x7000, 1u64 << 48, VtdPagePermissions::READ_WRITE), Err(VtdError::InvalidTableAddress));
    }

    #[test]
    fn keeps_adjacent_2m_windows_in_distinct_leaf_slots() {
        let mut table = SecondLevelPage::new(48);
        table.map_4k(0x0, 0x1000, VtdPagePermissions::READ_WRITE).unwrap();
        table.map_4k(0x1f_f000, 0x20_0000, VtdPagePermissions::READ_WRITE).unwrap();
        assert_eq!(table.translate(0x1f_f123, false), Ok(0x20_0123));
        assert_eq!(table.entry(511), Some(0x20_0003));
    }
}


/// Narrow backend contract for an already-mapped, exclusively leased VT-d
/// register aperture. Implementations must perform volatile MMIO accesses;
/// this module deliberately does not manufacture raw pointers.
pub trait VtdRegisterIo {
    fn read(&mut self, offset: u64, width: u8) -> Result<u64, VtdError>;
    fn write(&mut self, offset: u64, width: u8, value: u64) -> Result<(), VtdError>;
}

/// Checked access to one validated VT-d register aperture.
pub struct VtdRegisterWindow<'a, I: VtdRegisterIo> {
    io: &'a mut I,
    length: u64,
}

impl<'a, I: VtdRegisterIo> VtdRegisterWindow<'a, I> {
    pub fn new(
        io: &'a mut I,
        lease: crate::g2::registry::ResourceLease,
        register_base: u64,
        length: u64,
    ) -> Result<Self, VtdError> {
        validate_register_window(register_base, length)?;
        let range = lease.range();
        let end = register_base.checked_add(length).ok_or(VtdError::RegisterLeaseMismatch)?;
        if range.space != crate::g2::resource::AddressSpace::Mmio
            || register_base < range.start || end > range.end
        {
            return Err(VtdError::RegisterLeaseMismatch);
        }
        Ok(Self { io, length })
    }

    fn validate(&self, offset: u64, width: u8) -> Result<(), VtdError> {
        if !register_offset_valid(offset, width, self.length) {
            return Err(VtdError::InvalidRegisterAccess);
        }
        Ok(())
    }

    pub fn read32(&mut self, offset: u64) -> Result<u32, VtdError> {
        self.validate(offset, 4)?;
        let value = self.io.read(offset, 4)?;
        u32::try_from(value).map_err(|_| VtdError::RegisterIo)
    }

    pub fn read64(&mut self, offset: u64) -> Result<u64, VtdError> {
        self.validate(offset, 8)?;
        self.io.read(offset, 8)
    }

    pub fn write32(&mut self, offset: u64, value: u32) -> Result<(), VtdError> {
        self.validate(offset, 4)?;
        self.io.write(offset, 4, u64::from(value))
    }

    pub fn write64(&mut self, offset: u64, value: u64) -> Result<(), VtdError> {
        self.validate(offset, 8)?;
        self.io.write(offset, 8, value)
    }
}

#[cfg(test)]
mod register_io_tests {
    use super::*;

    #[derive(Default)]
    struct MockRegisters {
        values: [(u64, u8, u64); 8],
        len: usize,
        fail: bool,
    }

    impl VtdRegisterIo for MockRegisters {
        fn read(&mut self, offset: u64, width: u8) -> Result<u64, VtdError> {
            if self.fail { return Err(VtdError::RegisterIo); }
            self.values[..self.len].iter()
                .find(|(at, size, _)| *at == offset && *size == width)
                .map(|(_, _, value)| *value)
                .ok_or(VtdError::RegisterIo)
        }

        fn write(&mut self, offset: u64, width: u8, value: u64) -> Result<(), VtdError> {
            if self.fail { return Err(VtdError::RegisterIo); }
            if let Some(slot) = self.values[..self.len].iter_mut()
                .find(|(at, size, _)| *at == offset && *size == width)
            {
                slot.2 = value;
                return Ok(());
            }
            if self.len == self.values.len() { return Err(VtdError::RegisterIo); }
            self.values[self.len] = (offset, width, value);
            self.len += 1;
            Ok(())
        }
    }

    fn test_mmio_lease() -> crate::g2::registry::ResourceLease {
        use crate::g2::registry::ResourceManager;
        use crate::g2::resource::{AddressSpace, ResourceOwner, ResourceRange};
        let mut manager = ResourceManager::<2>::new();
        let range = ResourceRange::new(AddressSpace::Mmio, 0xfed9_0000, 0x1000).unwrap();
        manager.reserve(ResourceOwner(crate::e2::device_id::DeviceId::new(crate::e2::device_id::BusKind::Pci, 0, 1, 1).unwrap()), range).unwrap()
    }

    #[test]
    fn checked_window_reads_and_writes_aligned_registers() {
        let mut backend = MockRegisters::default();
        let lease = test_mmio_lease();
        let mut window = VtdRegisterWindow::new(&mut backend, lease, 0xfed9_0000, MIN_REGISTER_WINDOW).unwrap();
        window.write32(REG_GLOBAL_COMMAND, 0x1234).unwrap();
        window.write64(REG_ROOT_TABLE_ADDRESS, 0x8000).unwrap();
        assert_eq!(window.read32(REG_GLOBAL_COMMAND), Ok(0x1234));
        assert_eq!(window.read64(REG_ROOT_TABLE_ADDRESS), Ok(0x8000));
    }

    #[test]
    fn rejects_misaligned_out_of_range_and_unsupported_accesses() {
        let mut backend = MockRegisters::default();
        let lease = test_mmio_lease();
        let mut window = VtdRegisterWindow::new(&mut backend, lease, 0xfed9_0000, MIN_REGISTER_WINDOW).unwrap();
        assert_eq!(window.read64(REG_GLOBAL_COMMAND), Err(VtdError::InvalidRegisterAccess));
        assert_eq!(window.read32(MIN_REGISTER_WINDOW - 2), Err(VtdError::InvalidRegisterAccess));
        assert_eq!(window.write32(3, 1), Err(VtdError::InvalidRegisterAccess));
        assert_eq!(window.read32(MIN_REGISTER_WINDOW), Err(VtdError::InvalidRegisterAccess));
    }

    #[test]
    fn rejects_register_window_outside_its_mmio_lease() {
        use crate::g2::registry::ResourceManager;
        use crate::g2::resource::{AddressSpace, ResourceOwner, ResourceRange};
        let mut manager = ResourceManager::<2>::new();
        let range = ResourceRange::new(AddressSpace::Mmio, 0xfed9_0000, 0x80).unwrap();
        let lease = manager.reserve(ResourceOwner(crate::e2::device_id::DeviceId::new(crate::e2::device_id::BusKind::Pci, 0, 2, 1).unwrap()), range).unwrap();
        let mut backend = MockRegisters::default();
        assert!(matches!(
            VtdRegisterWindow::new(&mut backend, lease, 0xfed9_0000, MIN_REGISTER_WINDOW),
            Err(VtdError::RegisterLeaseMismatch)
        ));
    }

    #[test]
    fn propagates_backend_failures_without_claiming_register_success() {
        let mut backend = MockRegisters { fail: true, ..MockRegisters::default() };
        let lease = test_mmio_lease();
        let mut window = VtdRegisterWindow::new(&mut backend, lease, 0xfed9_0000, MIN_REGISTER_WINDOW).unwrap();
        assert_eq!(window.read32(REG_GLOBAL_STATUS), Err(VtdError::RegisterIo));
        assert_eq!(window.write64(REG_ROOT_TABLE_ADDRESS, 0x8000), Err(VtdError::RegisterIo));
    }
}


/// Validates and prepares a VT-d register aperture for the existing G2 MMIO
/// mapper. The returned handle is not mapped until the G2 MMIO mapping
/// operation succeeds with an E3-backed page mapper and configured uncached PAT.
pub fn prepare_register_mapping(
    lease: crate::g2::registry::ResourceLease,
    virtual_base: u64,
    register_base: u64,
    length: u64,
) -> Result<crate::g2::mmio::MmioMapping, VtdError> {
    validate_register_window(register_base, length)?;
    crate::g2::mmio::MmioRequest {
        physical: register_base,
        virtual_base,
        length,
    }
    .validate(lease)
    .map_err(|_| VtdError::MmioMapping)
}

#[cfg(test)]
mod register_mmio_mapping_tests {
    use super::*;
    use crate::g2::registry::ResourceManager;
    use crate::g2::resource::{AddressSpace, ResourceOwner, ResourceRange};

    fn lease(length: u64) -> crate::g2::registry::ResourceLease {
        let mut manager = ResourceManager::<2>::new();
        let range = ResourceRange::new(AddressSpace::Mmio, 0xfed9_0000, length).unwrap();
        let owner = ResourceOwner(crate::e2::device_id::DeviceId::new(
            crate::e2::device_id::BusKind::Pci, 0, 0, 0,
        ).unwrap());
        manager.reserve(owner, range).unwrap()
    }

    #[test]
    fn prepares_page_aligned_vtd_aperture_under_its_mmio_lease() {
        let mapping = prepare_register_mapping(
            lease(PAGE_4K), 0xffff_9000_0000_0000, 0xfed9_0000, MIN_REGISTER_WINDOW,
        ).unwrap();
        assert_eq!(mapping.mapped_physical(), 0xfed9_0000);
        assert_eq!(mapping.mapped_virtual(), 0xffff_9000_0000_0000);
        assert_eq!(mapping.mapped_length(), PAGE_4K);
        assert_eq!(mapping.mapped_pages(), 0);
        assert_eq!(mapping.lease().range().space, AddressSpace::Mmio);
    }

    #[test]
    fn rejects_aperture_not_fully_covered_by_lease() {
        assert_eq!(
            prepare_register_mapping(
                lease(0x80), 0xffff_9000_0000_0000, 0xfed9_0000, MIN_REGISTER_WINDOW,
            ).err(),
            Some(VtdError::MmioMapping),
        );
    }

    #[test]
    fn rejects_invalid_virtual_mapping_without_mapping_hardware() {
        assert_eq!(
            prepare_register_mapping(
                lease(PAGE_4K), 0x1234, 0xfed9_0000, MIN_REGISTER_WINDOW,
            ).err(),
            Some(VtdError::MmioMapping),
        );
    }
}


/// Opens checked VT-d register I/O only after the G2 MMIO handle is fully mapped.
/// The I/O backend must address the mapped virtual aperture and perform volatile
/// device accesses with the architecture's required ordering.
pub fn open_mapped_register_window<'a, I: VtdRegisterIo>(
    io: &'a mut I,
    mapping: &crate::g2::mmio::MmioMapping,
) -> Result<VtdRegisterWindow<'a, I>, VtdError> {
    if !mapping.is_mapped() || mapping.mapped_pages() != mapping.mapped_length() / PAGE_4K {
        return Err(VtdError::MmioMapping);
    }
    let register_base = mapping
        .mapped_physical()
        .checked_add(mapping.view_offset())
        .ok_or(VtdError::MmioMapping)?;
    VtdRegisterWindow::new(
        io,
        mapping.lease(),
        register_base,
        mapping.requested_length(),
    )
}


#[cfg(test)]
mod mapped_register_window_tests {
    use super::*;
    use crate::g2::mmio::{map_mmio, MmioError, MmioPageMapper};
    use crate::g2::registry::ResourceManager;
    use crate::g2::resource::{AddressSpace, ResourceOwner, ResourceRange};

    struct Mapper;
    impl MmioPageMapper for Mapper {
        fn map_device_page(&mut self, _: u64, _: u64) -> Result<(), MmioError> { Ok(()) }
        fn unmap_device_page(&mut self, _: u64) -> Result<(), MmioError> { Ok(()) }
    }
    #[derive(Default)]
    struct Io { reads: usize }
    impl VtdRegisterIo for Io {
        fn read(&mut self, _: u64, width: u8) -> Result<u64, VtdError> {
            self.reads += 1;
            Ok(if width == 4 { 0x1234 } else { 0x1234_5678 })
        }
        fn write(&mut self, _: u64, _: u8, _: u64) -> Result<(), VtdError> { Ok(()) }
    }

    #[test]
    fn refuses_unmapped_handle_then_opens_after_complete_mapping() {
        let mut manager = ResourceManager::<1>::new();
        let owner = ResourceOwner(crate::e2::device_id::DeviceId::new(
            crate::e2::device_id::BusKind::Pci, 0, 0, 0,
        ).unwrap());
        let lease = manager.reserve(owner, ResourceRange::new(
            AddressSpace::Mmio, 0xfed9_0000, PAGE_4K,
        ).unwrap()).unwrap();
        let mut mapping = prepare_register_mapping(
            lease, 0xffff_9000_0000_0000, 0xfed9_0000, MIN_REGISTER_WINDOW,
        ).unwrap();
        let mut io = Io::default();
        assert_eq!(open_mapped_register_window(&mut io, &mapping).err(), Some(VtdError::MmioMapping));
        map_mmio(&mut Mapper, &mut mapping).unwrap();
        let mut window = open_mapped_register_window(&mut io, &mapping).unwrap();
        assert_eq!(window.read32(REG_VERSION), Ok(0x1234));
        assert_eq!(io.reads, 1);
    }
}


/// Selects the single DRHD responsible for a PCI requester.
/// Explicit DMAR device scopes take precedence over an include-all unit.
/// A malformed or unresolvable explicit scope fails closed rather than silently
/// assigning the requester to a different remapping unit.
pub fn select_drhd_for_requester<T: PciTopology>(
    dmar: &crate::acpi::dmar::Dmar,
    requester: RequesterId,
    topology: &T,
) -> Result<usize, VtdError> {
    use crate::acpi::dmar::ScopeOwner;

    requester.validate()?;
    let mut explicit = None;
    for (index, unit) in dmar.drhd_units().iter().enumerate() {
        if unit.segment != requester.segment {
            continue;
        }
        for scope in dmar.device_scopes().iter().copied().filter(|scope| {
            scope.owner == ScopeOwner::Drhd && usize::from(scope.owner_index) == index
                && matches!(scope.scope_type, 1 | 2)
        }) {
            let resolved = resolve_device_scope(dmar, scope, ScopeOwner::Drhd, topology)?;
            if resolved == requester {
                if explicit.replace(index).is_some() {
                    return Err(VtdError::AmbiguousDrhd);
                }
            }
        }
    }
    if let Some(index) = explicit {
        return Ok(index);
    }

    let mut fallback = None;
    for (index, unit) in dmar.drhd_units().iter().enumerate() {
        if unit.segment == requester.segment && unit.include_all() {
            if fallback.replace(index).is_some() {
                return Err(VtdError::AmbiguousDrhd);
            }
        }
    }
    fallback.ok_or(VtdError::DrhdNotFound)
}

#[cfg(test)]
mod drhd_selection_tests {
    use super::*;
    use crate::acpi::dmar::{
        DeviceScope, DrhdUnit, Dmar, PciPathElement, ScopeOwner,
        MAX_DEVICE_SCOPES, MAX_DRHD_UNITS, MAX_RMRR_REGIONS, MAX_SCOPE_PATH_ELEMENTS,
    };

    struct Topology;
    impl PciTopology for Topology {
        fn function_exists(&self, segment: u16, bus: u8, device: u8, function: u8) -> bool {
            segment == 0 && ((bus == 0 && device == 2 && function == 0)
                || (bus == 3 && device == 5 && function == 1))
        }
        fn bridge_secondary_bus(&self, segment: u16, bus: u8, device: u8, function: u8) -> Option<u8> {
            if (segment, bus, device, function) == (0, 0, 2, 0) { Some(3) } else { None }
        }
    }

    fn dmar() -> Dmar {
        let mut value = Dmar {
            host_address_width: 47, flags: 0,
            drhd: [DrhdUnit::EMPTY; MAX_DRHD_UNITS], drhd_count: 2,
            rmrr: [crate::acpi::dmar::RmrrRegion::EMPTY; MAX_RMRR_REGIONS], rmrr_count: 0,
            scopes: [DeviceScope::EMPTY; MAX_DEVICE_SCOPES], scope_count: 1,
            scope_paths: [PciPathElement::EMPTY; MAX_SCOPE_PATH_ELEMENTS], scope_path_count: 2,
            unsupported_structures: 0,
        };
        value.drhd[0] = DrhdUnit { flags: 0, segment: 0, register_base: 0xfed9_0000 };
        value.drhd[1] = DrhdUnit { flags: 1, segment: 0, register_base: 0xfeda_0000 };
        value.scopes[0] = DeviceScope {
            owner: ScopeOwner::Drhd, owner_index: 0, scope_type: 1,
            enumeration_id: 0, start_bus: 0, path_start: 0, path_count: 2,
        };
        value.scope_paths[0] = PciPathElement { device: 2, function: 0 };
        value.scope_paths[1] = PciPathElement { device: 5, function: 1 };
        value
    }

    #[test]
    fn explicit_scope_wins_over_include_all_fallback() {
        let table = dmar();
        let requester = RequesterId { segment: 0, bus: 3, device: 5, function: 1 };
        assert_eq!(select_drhd_for_requester(&table, requester, &Topology), Ok(0));
    }

    #[test]
    fn include_all_is_used_when_no_explicit_scope_matches() {
        let table = dmar();
        let requester = RequesterId { segment: 0, bus: 0, device: 7, function: 0 };
        assert_eq!(select_drhd_for_requester(&table, requester, &Topology), Ok(1));
    }

    #[test]
    fn segment_mismatch_never_uses_another_segments_include_all_unit() {
        let table = dmar();
        let requester = RequesterId { segment: 2, bus: 0, device: 7, function: 0 };
        assert_eq!(select_drhd_for_requester(&table, requester, &Topology), Err(VtdError::DrhdNotFound));
    }

    #[test]
    fn duplicate_include_all_units_are_rejected_as_ambiguous() {
        let mut table = dmar();
        table.drhd[0].flags = 1;
        let requester = RequesterId { segment: 0, bus: 0, device: 7, function: 0 };
        assert_eq!(select_drhd_for_requester(&table, requester, &Topology), Err(VtdError::AmbiguousDrhd));
    }
}


#[cfg(test)]
mod drhd_root_ownership_tests {
    use super::*;
    use crate::acpi::dmar::{
        DeviceScope, DrhdUnit, Dmar, PciPathElement, ScopeOwner,
        MAX_DEVICE_SCOPES, MAX_DRHD_UNITS, MAX_RMRR_REGIONS, MAX_SCOPE_PATH_ELEMENTS,
    };

    struct Topology;
    impl PciTopology for Topology {
        fn function_exists(&self, segment: u16, bus: u8, device: u8, function: u8) -> bool {
            segment == 0 && bus == 0 && matches!(device, 2 | 3) && function == 0
        }
        fn bridge_secondary_bus(&self, _: u16, _: u8, _: u8, _: u8) -> Option<u8> { None }
    }

    fn table() -> Dmar {
        let mut dmar = Dmar {
            host_address_width: 47, flags: 0,
            drhd: [DrhdUnit::EMPTY; MAX_DRHD_UNITS], drhd_count: 2,
            rmrr: [crate::acpi::dmar::RmrrRegion::EMPTY; MAX_RMRR_REGIONS], rmrr_count: 0,
            scopes: [DeviceScope::EMPTY; MAX_DEVICE_SCOPES], scope_count: 1,
            scope_paths: [PciPathElement::EMPTY; MAX_SCOPE_PATH_ELEMENTS], scope_path_count: 1,
            unsupported_structures: 0,
        };
        dmar.drhd[0] = DrhdUnit { flags: 0, segment: 0, register_base: 0xfed9_0000 };
        dmar.drhd[1] = DrhdUnit { flags: 1, segment: 0, register_base: 0xfeda_0000 };
        dmar.scopes[0] = DeviceScope {
            owner: ScopeOwner::Drhd, owner_index: 0, scope_type: 1,
            enumeration_id: 0, start_bus: 0, path_start: 0, path_count: 1,
        };
        dmar.scope_paths[0] = PciPathElement { device: 2, function: 0 };
        dmar
    }

    #[test]
    fn installs_requester_only_into_the_drhd_selected_by_dmar() {
        let dmar = table();
        let requester = RequesterId { segment: 0, bus: 0, device: 2, function: 0 };
        let entry = RootEntry::present(0x4000).unwrap();
        let mut selected = DrhdRootTable::new(&dmar, 0).unwrap();
        selected.install_for_requester(&dmar, requester, &Topology, entry).unwrap();
        assert_eq!(selected.get(requester), Ok(entry));
        assert_eq!(selected.drhd_index(), 0);
    }

    #[test]
    fn rejects_installing_a_requester_into_another_same_segment_drhd() {
        let dmar = table();
        let requester = RequesterId { segment: 0, bus: 0, device: 2, function: 0 };
        let entry = RootEntry::present(0x4000).unwrap();
        let mut wrong_owner = DrhdRootTable::new(&dmar, 1).unwrap();
        assert_eq!(
            wrong_owner.install_for_requester(&dmar, requester, &Topology, entry),
            Err(VtdError::DrhdOwnershipMismatch),
        );
    }

    #[test]
    fn rejects_nonexistent_drhd_table_owner() {
        assert_eq!(DrhdRootTable::new(&table(), 2).err(), Some(VtdError::DrhdNotFound));
    }
}


#[cfg(test)]
mod requester_rmrr_tests {
    use super::*;
    use crate::acpi::dmar::{DeviceScope, DrhdUnit, Dmar, PciPathElement, RmrrRegion, ScopeOwner, MAX_DEVICE_SCOPES, MAX_DRHD_UNITS, MAX_RMRR_REGIONS, MAX_SCOPE_PATH_ELEMENTS};
    struct Topology;
    impl PciTopology for Topology {
        fn function_exists(&self, segment: u16, bus: u8, device: u8, function: u8) -> bool { segment == 0 && bus == 0 && device == 2 && function == 0 }
        fn bridge_secondary_bus(&self, _: u16, _: u8, _: u8, _: u8) -> Option<u8> { None }
    }
    fn dmar() -> Dmar {
        let mut value = Dmar { host_address_width: 47, flags: 0, drhd: [DrhdUnit::EMPTY; MAX_DRHD_UNITS], drhd_count: 0, rmrr: [RmrrRegion::EMPTY; MAX_RMRR_REGIONS], rmrr_count: 2, scopes: [DeviceScope::EMPTY; MAX_DEVICE_SCOPES], scope_count: 2, scope_paths: [PciPathElement::EMPTY; MAX_SCOPE_PATH_ELEMENTS], scope_path_count: 2, unsupported_structures: 0 };
        value.rmrr[0] = RmrrRegion { segment: 0, base: 0x1234, limit: 0x2fff };
        value.rmrr[1] = RmrrRegion { segment: 0, base: 0x8000, limit: 0x8fff };
        for index in 0..2 {
            value.scopes[index] = DeviceScope { owner: ScopeOwner::Rmrr, owner_index: index as u8, scope_type: 1, enumeration_id: 0, start_bus: 0, path_start: index as u16, path_count: 1 };
            value.scope_paths[index] = PciPathElement { device: if index == 0 { 2 } else { 3 }, function: 0 };
        }
        value
    }
    #[test] fn returns_only_associated_regions_and_rounds_outward() {
        let table = dmar(); let requester = RequesterId { segment: 0, bus: 0, device: 2, function: 0 };
        let mappings = rmrr_mappings_for_requester(&table, requester, &Topology).unwrap();
        assert_eq!(mappings.len(), 1);
        assert_eq!(mappings.iter().next(), Some(RmrrMapping { region_index: 0, physical_start: 0x1000, length: 0x2000 }));
    }
    #[test] fn does_not_assign_another_devices_reserved_region() {
        let table = dmar(); let requester = RequesterId { segment: 0, bus: 0, device: 4, function: 0 };
        assert!(rmrr_mappings_for_requester(&table, requester, &Topology).unwrap().is_empty());
    }
    #[test] fn rejects_ranges_outside_host_physical_address_width() {
        let mut table = dmar(); table.rmrr[0].limit = 1u64 << 47;
        let requester = RequesterId { segment: 0, bus: 0, device: 2, function: 0 };
        assert_eq!(rmrr_mappings_for_requester(&table, requester, &Topology).err(), Some(VtdError::InvalidRmrrRange));
    }
}
