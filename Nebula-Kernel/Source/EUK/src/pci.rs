//! Native EUK PCI configuration access, read-only BAR discovery, and E2 registration.
//!
//! Discovery reuses the existing platform HAL scanner (`hal_pci::enumerate`) rather than
//! introducing a second topology walker. Hardware mechanism #1 port I/O is reused from
//! `smp/msi.rs` through its `PciConfig`/`PortPci` contract. This module deliberately does not
//! size BARs, claim resources, enable bus mastering, map MMIO, bind drivers, or start devices.

use crate::e2::bus::{BusDescriptor, BusError, DeviceSink};
use crate::e2::device::{DeviceClass, DeviceDescriptor, DeviceState};
use crate::e2::device_id::{BusKind, DeviceId};
use crate::e2::device_registry::{DeviceRegistry, RegistryError};
use crate::hal_pci::{self, ConfigAccess, DeviceKind, PciDevice};

pub const CONFIG_SPACE_BYTES: u16 = 256;
pub const PCI_COMMAND_IO_SPACE: u16 = 1 << 0;
pub const PCI_COMMAND_MEMORY_SPACE: u16 = 1 << 1;
pub const PCI_COMMAND_BUS_MASTER: u16 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PciDecode { Io, Memory }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    InvalidDevice,
    InvalidOffset,
    InvalidWidth,
    Backend,
    Ecam(EcamError),
}

/// Constructs the address register value for PCI configuration mechanism #1.
/// Segment is implicitly zero: legacy CF8/CFC cannot address other PCI segments.
pub fn config_address(bus: u8, device: u8, function: u8, offset: u16) -> Result<u32, ConfigError> {
    if device >= 32 || function >= 8 {
        return Err(ConfigError::InvalidDevice);
    }
    if offset >= CONFIG_SPACE_BYTES || offset & 3 != 0 {
        return Err(ConfigError::InvalidOffset);
    }
    Ok(0x8000_0000
        | (u32::from(bus) << 16)
        | (u32::from(device) << 11)
        | (u32::from(function) << 8)
        | u32::from(offset))
}

/// Checked, BDF-qualified view of the existing mechanism #1 width-specific access contract.
/// The backend is the existing `smp::msi::PortPci` implementation in production and a mock in
/// host tests. Width-specific calls preserve PCI status-register W1C semantics.
pub trait ConfigPortAccess {
    fn read8(&mut self, bus: u8, device: u8, function: u8, offset: u16) -> Result<u8, ConfigError>;
    fn read16(&mut self, bus: u8, device: u8, function: u8, offset: u16) -> Result<u16, ConfigError>;
    fn read32(&mut self, bus: u8, device: u8, function: u8, offset: u16) -> Result<u32, ConfigError>;
    fn write8(&mut self, bus: u8, device: u8, function: u8, offset: u16, value: u8) -> Result<(), ConfigError>;
    fn write16(&mut self, bus: u8, device: u8, function: u8, offset: u16, value: u16) -> Result<(), ConfigError>;
    fn write32(&mut self, bus: u8, device: u8, function: u8, offset: u16, value: u32) -> Result<(), ConfigError>;
}

/// Production adapter over the existing C5 PCI mechanism #1 implementation.
/// It is not compiled into host tests, so privileged I/O can never run there.
#[cfg(all(target_arch = "x86_64", euk_pci))]
pub struct HardwareConfigAccess(());

#[cfg(all(target_arch = "x86_64", euk_pci))]
impl HardwareConfigAccess {
    /// # Safety
    /// Caller must execute at CPL0 (or have I/O permission), keep interrupts disabled, and
    /// guarantee no other CPU/context accesses CF8/CFC concurrently. G1 invokes this on the BSP
    /// before AP startup and explicitly executes `cli` first.
    pub const unsafe fn new() -> Self { Self(()) }
}

#[cfg(all(target_arch = "x86_64", euk_pci))]
impl ConfigPortAccess for HardwareConfigAccess {
    fn read8(&mut self, bus:u8, device:u8, function:u8, offset:u16) -> Result<u8,ConfigError> {
        let mut cfg = crate::smp::msi::PortPci { bus, dev: device, func: function };
        Ok(crate::smp::msi::PciConfig::read8(&mut cfg, offset))
    }
    fn read16(&mut self, bus:u8, device:u8, function:u8, offset:u16) -> Result<u16,ConfigError> {
        let mut cfg = crate::smp::msi::PortPci { bus, dev: device, func: function };
        Ok(crate::smp::msi::PciConfig::read16(&mut cfg, offset))
    }
    fn read32(&mut self, bus:u8, device:u8, function:u8, offset:u16) -> Result<u32,ConfigError> {
        let mut cfg = crate::smp::msi::PortPci { bus, dev: device, func: function };
        Ok(crate::smp::msi::PciConfig::read32(&mut cfg, offset))
    }
    fn write8(&mut self, bus:u8, device:u8, function:u8, offset:u16, value:u8) -> Result<(),ConfigError> {
        let mut cfg = crate::smp::msi::PortPci { bus, dev: device, func: function };
        crate::smp::msi::PciConfig::write8(&mut cfg, offset, value);
        Ok(())
    }
    fn write16(&mut self, bus:u8, device:u8, function:u8, offset:u16, value:u16) -> Result<(),ConfigError> {
        let mut cfg = crate::smp::msi::PortPci { bus, dev: device, func: function };
        crate::smp::msi::PciConfig::write16(&mut cfg, offset, value);
        Ok(())
    }
    fn write32(&mut self, bus:u8, device:u8, function:u8, offset:u16, value:u32) -> Result<(),ConfigError> {
        let mut cfg = crate::smp::msi::PortPci { bus, dev: device, func: function };
        crate::smp::msi::PciConfig::write32(&mut cfg, offset, value);
        Ok(())
    }
}

/// Bounds-checking wrapper around a width-specific config backend.
pub struct ConfigMechanism1<P: ConfigPortAccess> {
    io: P,
    last_error: Option<ConfigError>,
}

impl<P: ConfigPortAccess> ConfigMechanism1<P> {
    pub const fn new(io: P) -> Self { Self { io, last_error: None } }

    fn check_byte(device:u8, function:u8, offset:u16) -> Result<(),ConfigError> {
        if device >= 32 || function >= 8 { return Err(ConfigError::InvalidDevice); }
        if offset >= CONFIG_SPACE_BYTES { return Err(ConfigError::InvalidOffset); }
        Ok(())
    }

    fn record<T>(&mut self, result: Result<T, ConfigError>) -> Result<T, ConfigError> {
        if let Err(error) = &result { self.last_error = Some(*error); }
        result
    }

    pub fn read_byte(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u8,ConfigError> {
        Self::check_byte(d,f,o)?;
        let result=self.io.read8(b,d,f,o); self.record(result)
    }
    pub fn write_byte(&mut self,b:u8,d:u8,f:u8,o:u16,v:u8)->Result<(),ConfigError> {
        Self::check_byte(d,f,o)?;
        let result=self.io.write8(b,d,f,o,v); self.record(result)
    }
    pub fn read_word(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u16,ConfigError> {
        Self::check_byte(d,f,o)?;
        if o&1!=0 || o&3==3 { return Err(ConfigError::InvalidWidth); }
        let result=self.io.read16(b,d,f,o); self.record(result)
    }
    /// Native 16-bit write: status at 0x06 never becomes a command/status dword RMW.
    pub fn write_word(&mut self,b:u8,d:u8,f:u8,o:u16,v:u16)->Result<(),ConfigError> {
        Self::check_byte(d,f,o)?;
        if o&1!=0 || o&3==3 { return Err(ConfigError::InvalidWidth); }
        let result=self.io.write16(b,d,f,o,v); self.record(result)
    }
    pub fn read_dword(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u32,ConfigError> {
        config_address(b,d,f,o)?;
        let result=self.io.read32(b,d,f,o); self.record(result)
    }
    pub fn write_dword(&mut self,b:u8,d:u8,f:u8,o:u16,v:u32)->Result<(),ConfigError> {
        config_address(b,d,f,o)?;
        let result=self.io.write32(b,d,f,o,v); self.record(result)
    }
    pub fn take_error(&mut self)->Option<ConfigError>{self.last_error.take()}
    /// Enables or disables only the selected PCI address decoder. The command register
    /// is accessed as a native 16-bit field so the adjacent W1C status register is never
    /// read-modify-written as part of a 32-bit transaction. Bus mastering is never changed.
    pub fn set_decode_enabled(
        &mut self,
        bus: u8,
        device: u8,
        function: u8,
        decode: PciDecode,
        enabled: bool,
    ) -> Result<u16, ConfigError> {
        const COMMAND_OFFSET: u16 = 0x04;
        let bit = match decode {
            PciDecode::Io => PCI_COMMAND_IO_SPACE,
            PciDecode::Memory => PCI_COMMAND_MEMORY_SPACE,
        };
        let current = self.read_word(bus, device, function, COMMAND_OFFSET)?;
        let updated = if enabled { current | bit } else { current & !bit };
        if updated != current {
            self.write_word(bus, device, function, COMMAND_OFFSET, updated)?;
        }
        Ok(updated)
    }

    pub fn into_io(self)->P{self.io}
}

impl<P: ConfigPortAccess> ConfigAccess for ConfigMechanism1<P> {
    fn read32(&mut self,b:u8,d:u8,f:u8,o:u16)->u32 {
        match self.read_dword(b,d,f,o) { Ok(value)=>value, Err(error)=>{self.last_error=Some(error);u32::MAX} }
    }
    fn write32(&mut self,b:u8,d:u8,f:u8,o:u16,v:u32) {
        if let Err(error)=self.write_dword(b,d,f,o,v) { self.last_error=Some(error); }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarKind { IoPort, Memory32, MemoryBelow1M, Memory64 }

/// Read-only BAR description. `size` is intentionally absent: G1 does not destructively probe
/// BAR masks, so no size or ownership is inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarInfo {
    pub base: u64,
    pub kind: BarKind,
    pub prefetchable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarError { ReservedMemoryType, MissingUpperDword, AllOnesEncoding }

pub fn decode_bar(low: u32, high: Option<u32>) -> Result<Option<BarInfo>, BarError> {
    if low == 0 { return Ok(None); }
    if low == u32::MAX { return Err(BarError::AllOnesEncoding); }
    if low & 1 != 0 {
        if low & 2 != 0 { return Err(BarError::ReservedMemoryType); }
        let base = u64::from(low & !3);
        return Ok((base != 0).then_some(BarInfo { base, kind: BarKind::IoPort, prefetchable: false }));
    }
    let ty = (low >> 1) & 3;
    let prefetchable = low & 8 != 0;
    let (base, kind) = match ty {
        0 => (u64::from(low & !0xF), BarKind::Memory32),
        1 => (u64::from(low & 0x000F_FFF0), BarKind::MemoryBelow1M),
        2 => {
            let upper = high.ok_or(BarError::MissingUpperDword)?;
            ((u64::from(upper) << 32) | u64::from(low & !0xF), BarKind::Memory64)
        }
        _ => return Err(BarError::ReservedMemoryType),
    };
    Ok((base != 0).then_some(BarInfo { base, kind, prefetchable }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciFunction {
    pub raw: PciDevice,
    pub class_code: u8,
    pub subclass: u8,
    pub programming_interface: u8,
    pub revision_id: u8,
    pub parent: Option<DeviceId>,
    pub bars: [Option<BarInfo>; 6],
}

pub struct PciInventory<const N: usize> {
    /// Root bus descriptor for legacy PCI segment zero.
    pub bus: BusDescriptor,
    entries: [Option<PciFunction>; N],
    len: usize,
}
impl<const N: usize> PciInventory<N> {
    pub const fn new() -> Self {
        Self { bus: BusDescriptor { id: 1, kind: BusKind::Pci, parent: None }, entries: [None; N], len: 0 }
    }
    pub const fn len(&self) -> usize { self.len }
    pub const fn is_empty(&self) -> bool { self.len == 0 }
    fn clear(&mut self) {
        self.entries = [None; N];
        self.len = 0;
    }
    fn push(&mut self, item: PciFunction) -> Result<(), PciError> {
        if self.len >= N { return Err(PciError::Capacity); }
        self.entries[self.len] = Some(item);
        self.len += 1;
        Ok(())
    }
    pub fn iter(&self) -> impl Iterator<Item = &PciFunction> {
        self.entries[..self.len].iter().filter_map(Option::as_ref)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PciError {
    Enumeration(hal_pci::PciError),
    Config(ConfigError),
    MalformedBridge,
    DuplicateSecondaryBus,
    InvalidBar(BarError),
    Registry(RegistryError),
    Bus(BusError),
    Capacity,
}
impl PciError {
    /// Stable compact serial-report code; detailed variants remain available to callers.
    pub const fn code(self) -> u8 {
        match self {
            Self::Enumeration(hal_pci::PciError::Full) => 1,
            Self::Enumeration(hal_pci::PciError::TooDeep) => 2,
            Self::Config(_) => 3,
            Self::MalformedBridge => 4,
            Self::DuplicateSecondaryBus => 5,
            Self::InvalidBar(_) => 6,
            Self::Registry(RegistryError::Full) => 7,
            Self::Registry(RegistryError::Duplicate) => 8,
            Self::Registry(_) => 9,
            Self::Bus(BusError::Full) => 10,
            Self::Bus(BusError::InvalidTopology) => 11,
            Self::Bus(_) => 12,
            Self::Capacity => 13,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Bdf { bus: u8, device: u8, function: u8 }

pub fn device_id(bus: u8, device: u8, function: u8) -> DeviceId {
    // The BDF is encoded without loss in 24 bits; generation 1 is stable for boot-time discovery.
    match DeviceId::new(BusKind::Pci, 0, ((bus as u32) << 16) | ((device as u32) << 8) | function as u32, 1) {
        Ok(id) => id,
        Err(_) => unreachable!(),
    }
}

pub const fn map_device_class(class: u8) -> DeviceClass {
    match class {
        0x01 => DeviceClass::Storage,
        0x02 => DeviceClass::Network,
        0x03 => DeviceClass::Display,
        0x06 | 0x0C => DeviceClass::Bus,
        0x0B | 0x08 => DeviceClass::System,
        _ => DeviceClass::Other,
    }
}

/// Enumerates segment zero using the established HAL walker, validates bridge parentage, reads
/// class/revision/BAR metadata without modifying hardware, and registers discovered devices.
/// Driver matching and startup are deliberately not invoked.
pub fn discover<C: ConfigAccess + ConfigErrorSource, const N: usize>(
    cfg: &mut C,
    registry: &mut DeviceRegistry<N>,
) -> Result<PciInventory<N>, PciError> {
    let mut inventory = PciInventory::<N>::new();
    discover_into(cfg, registry, &mut inventory)?;
    Ok(inventory)
}

/// In-place variant for boot code: caller can place the bounded inventory in static storage and
/// avoid a large temporary return value on the small bootstrap stack.
pub fn discover_into<C: ConfigAccess + ConfigErrorSource, const N: usize>(
    cfg: &mut C,
    registry: &mut DeviceRegistry<N>,
    inventory: &mut PciInventory<N>,
) -> Result<(), PciError> {
    inventory.clear();
    let result = discover_into_inner(cfg, registry, inventory);
    if result.is_err() {
        // Never expose a partial inventory after a failed scan or registration preflight.
        inventory.clear();
    }
    result
}

fn discover_into_inner<C: ConfigAccess + ConfigErrorSource, const N: usize>(
    cfg: &mut C,
    registry: &mut DeviceRegistry<N>,
    inventory: &mut PciInventory<N>,
) -> Result<(), PciError> {
    inventory.bus = BusDescriptor { id: 1, kind: BusKind::Pci, parent: None }
        .validate().map_err(PciError::Bus)?;
    let mut sink = DeviceSink::<N>::new();
    let enumeration = hal_pci::enumerate::<C, N>(cfg);
    // Prefer a concrete backend/configuration error over the HAL's sentinel-derived
    // Full/TooDeep result when a failed access was represented as 0xFFFF_FFFF.
    if let Some(error) = cfg.take_config_error() { return Err(PciError::Config(error)); }
    let (found, count) = enumeration.map_err(PciError::Enumeration)?;

    let mut parent_bus: [Option<Bdf>; 256] = [None; 256];
    for d in found[..count].iter().flatten() {
        if d.kind == DeviceKind::Bridge && d.header == 1 {
            let buses = cfg.read32(d.bus, d.dev, d.func, 0x18);
            if let Some(error) = cfg.take_config_error() { return Err(PciError::Config(error)); }
            let primary = buses as u8;
            let secondary = (buses >> 8) as u8;
            let subordinate = (buses >> 16) as u8;
            if primary != d.bus || secondary == 0 || secondary == d.bus || subordinate < secondary {
                return Err(PciError::MalformedBridge);
            }
            let slot = &mut parent_bus[secondary as usize];
            if slot.is_some() { return Err(PciError::DuplicateSecondaryBus); }
            *slot = Some(Bdf { bus: d.bus, device: d.dev, function: d.func });
        }
    }

    for d in found[..count].iter().flatten() {
        let class_reg = cfg.read32(d.bus, d.dev, d.func, 8);
        if let Some(error) = cfg.take_config_error() { return Err(PciError::Config(error)); }
        let class_code = (class_reg >> 24) as u8;
        let subclass = (class_reg >> 16) as u8;
        let programming_interface = (class_reg >> 8) as u8;
        let revision_id = class_reg as u8;
        let parent = parent_bus[d.bus as usize].map(|p| device_id(p.bus, p.device, p.function));
        let mut bars = [None; 6];
        let bar_count = match d.header { 0 => 6, 1 => 2, 2 => 1, _ => 0 };
        let mut index = 0u8;
        while index < bar_count {
            let offset = 0x10 + u16::from(index) * 4;
            let low = cfg.read32(d.bus, d.dev, d.func, offset);
            if let Some(error) = cfg.take_config_error() { return Err(PciError::Config(error)); }
            let is_64 = low & 1 == 0 && ((low >> 1) & 3) == 2;
            let high = if is_64 && index + 1 < bar_count {
                let value = cfg.read32(d.bus, d.dev, d.func, offset + 4);
                if let Some(error) = cfg.take_config_error() { return Err(PciError::Config(error)); }
                Some(value)
            } else { None };
            let decoded = decode_bar(low, high).map_err(PciError::InvalidBar)?;
            bars[index as usize] = decoded;
            index += if is_64 { 2 } else { 1 };
        }
        let descriptor = DeviceDescriptor {
            id: device_id(d.bus, d.dev, d.func),
            parent,
            class: map_device_class(class_code),
            vendor: d.vendor,
            product: d.device,
            revision: u32::from(revision_id),
            state: DeviceState::Discovered,
            failure: None,
        };
        sink.emit(descriptor).map_err(PciError::Bus)?;
        inventory.push(PciFunction {
            raw: *d,
            class_code,
            subclass,
            programming_interface,
            revision_id,
            parent,
            bars,
        })?;
    }

    // Preflight registry capacity and all identities before the first write. The subsequent
    // registrations are then infallible under the fixed-capacity, single-CPU boot contract.
    if registry.len().checked_add(inventory.len()).is_none_or(|total| total > N) {
        return Err(PciError::Registry(RegistryError::Full));
    }
    for descriptor in sink.iter() {
        if registry.get(descriptor.id).is_some() {
            return Err(PciError::Registry(RegistryError::Duplicate));
        }
    }
    for descriptor in sink.iter() {
        registry.register(*descriptor).map_err(PciError::Registry)?;
    }
    Ok(())
}

/// Error channel layered over the HAL's legacy no-error-return ConfigAccess trait.
/// Hardware access can therefore surface rejected addresses without changing the shared parser.
pub trait ConfigErrorSource { fn take_config_error(&mut self) -> Option<ConfigError>; }

impl<P: ConfigPortAccess> ConfigErrorSource for ConfigMechanism1<P> {
    fn take_config_error(&mut self) -> Option<ConfigError> { self.take_error() }
}

/// Validated PCIe ECAM allocation derived from an ACPI MCFG entry. This describes a window only;
/// it does not map physical memory or make ECAM access available to the running kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcamRegion {
    pub base: u64,
    pub segment: u16,
    pub start_bus: u8,
    pub end_bus: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcamError { InvalidRegion, AddressOverflow, BusOutOfRange, InvalidBdf, InvalidOffset, Overlap, Unmapped }

impl EcamRegion {
    pub fn validate(self) -> Result<Self, EcamError> {
        if self.base & 0x000F_FFFF != 0 || self.end_bus < self.start_bus {
            return Err(EcamError::InvalidRegion);
        }
        self.base.checked_add((u64::from(self.end_bus) - u64::from(self.start_bus) + 1) << 20)
            .ok_or(EcamError::AddressOverflow)?;
        Ok(self)
    }
    pub fn physical_end(self) -> Result<u64, EcamError> {
        let region = self.validate()?;
        region.base.checked_add((u64::from(region.end_bus) - u64::from(region.start_bus) + 1) << 20)
            .ok_or(EcamError::AddressOverflow)
    }
}

/// Validates every parsed MCFG allocation, including physical-range arithmetic and overlap.
pub fn validate_mcfg_regions<const N: usize>(
    regions: &[Option<EcamRegion>; N], count: usize,
) -> Result<(), EcamError> {
    if count > N { return Err(EcamError::InvalidRegion); }
    for i in 0..count {
        let current = regions[i].ok_or(EcamError::InvalidRegion)?.validate()?;
        let current_end = current.physical_end()?;
        for prior in regions[..i].iter().flatten().copied() {
            let prior = prior.validate()?;
            let prior_end = prior.physical_end()?;
            let bus_overlap = current.segment == prior.segment
                && current.start_bus <= prior.end_bus && prior.start_bus <= current.end_bus;
            let physical_overlap = current.base < prior_end && prior.base < current_end;
            if bus_overlap || physical_overlap { return Err(EcamError::Overlap); }
        }
    }
    Ok(())
}

/// Computes a 4-KiB ECAM function-register address after validating the allocation and BDF.
pub fn ecam_config_address(
    region: EcamRegion, bus: u8, device: u8, function: u8, offset: u16,
) -> Result<u64, EcamError> {
    let region = region.validate()?;
    if bus < region.start_bus || bus > region.end_bus { return Err(EcamError::BusOutOfRange); }
    if device >= 32 || function >= 8 { return Err(EcamError::InvalidBdf); }
    if offset >= 4096 || offset & 3 != 0 { return Err(EcamError::InvalidOffset); }
    let bus_offset = (u64::from(bus - region.start_bus)).checked_shl(20).ok_or(EcamError::AddressOverflow)?;
    let dev_offset = u64::from(device).checked_shl(15).ok_or(EcamError::AddressOverflow)?;
    let fn_offset = u64::from(function).checked_shl(12).ok_or(EcamError::AddressOverflow)?;
    region.base.checked_add(bus_offset)
        .and_then(|v| v.checked_add(dev_offset))
        .and_then(|v| v.checked_add(fn_offset))
        .and_then(|v| v.checked_add(u64::from(offset)))
        .ok_or(EcamError::AddressOverflow)
}

/// Future mapping backend contract. G1 intentionally supplies no implementation because EUK's
/// current bootstrap virtual-memory mapping does not establish safe arbitrary MMIO mappings.
pub trait EcamMapping {
    fn read32(&mut self, mapped_physical_address: u64) -> Result<u32, EcamError>;
    fn write32(&mut self, mapped_physical_address: u64, value: u32) -> Result<(), EcamError>;
}

pub struct EcamConfigAccess<M: EcamMapping> {
    region: EcamRegion,
    mapping: M,
    last_error: Option<ConfigError>,
}
impl<M: EcamMapping> EcamConfigAccess<M> {
    pub fn new(region: EcamRegion, mapping: M) -> Result<Self, EcamError> {
        Ok(Self { region: region.validate()?, mapping, last_error: None })
    }
    pub fn into_mapping(self) -> M { self.mapping }
}
impl<M: EcamMapping> ConfigErrorSource for EcamConfigAccess<M> {
    fn take_config_error(&mut self) -> Option<ConfigError> { self.last_error.take() }
}
impl<M: EcamMapping> ConfigAccess for EcamConfigAccess<M> {
    fn read32(&mut self, bus:u8, dev:u8, func:u8, off:u16) -> u32 {
        let address = match ecam_config_address(self.region,bus,dev,func,off) {
            Ok(address) => address,
            Err(error) => { self.last_error=Some(ConfigError::Ecam(error)); return u32::MAX; }
        };
        match self.mapping.read32(address) {
            Ok(value) => value,
            Err(error) => { self.last_error=Some(ConfigError::Ecam(error)); u32::MAX }
        }
    }
    fn write32(&mut self,bus:u8,dev:u8,func:u8,off:u16,value:u32) {
        let address = match ecam_config_address(self.region,bus,dev,func,off) {
            Ok(address) => address,
            Err(error) => { self.last_error=Some(ConfigError::Ecam(error)); return; }
        };
        if let Err(error)=self.mapping.write32(address,value) { self.last_error=Some(ConfigError::Ecam(error)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hal_pci::mock::Mock;

    impl ConfigErrorSource for Mock {
        fn take_config_error(&mut self) -> Option<ConfigError> { None }
    }

    fn add_device(m: &mut Mock, bus: u8, dev: u8, func: u8, vendor: u16, product: u16, class: u32, header: u32) {
        m.set(bus, dev, func, 0, (u32::from(product) << 16) | u32::from(vendor));
        m.set(bus, dev, func, 8, class << 8);
        m.set(bus, dev, func, 0x0C, header << 16);
        // An unimplemented BAR reads as zero on hardware; the HAL mock defaults absent
        // registers to all ones, so initialize the BAR window explicitly for this fixture.
        for offset in (0x10..=0x24).step_by(4) {
            m.set(bus, dev, func, offset, 0);
        }
    }

    #[derive(Default)]
    struct FakeConfigAccess { regs: std::collections::BTreeMap<(u8,u8,u8,u16),u32>, widths: std::vec::Vec<u8> }
    impl FakeConfigAccess {
        fn get(&self,b:u8,d:u8,f:u8,o:u16)->u32 { *self.regs.get(&(b,d,f,o&!3)).unwrap_or(&u32::MAX) }
        fn put(&mut self,b:u8,d:u8,f:u8,o:u16,v:u32) { self.regs.insert((b,d,f,o&!3),v); }
    }
    impl ConfigPortAccess for FakeConfigAccess {
        fn read8(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u8,ConfigError>{let shift=u32::from(o&3)*8;Ok((self.get(b,d,f,o)>>shift) as u8)}
        fn read16(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u16,ConfigError>{let shift=u32::from(o&3)*8;Ok((self.get(b,d,f,o)>>shift) as u16)}
        fn read32(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u32,ConfigError>{Ok(self.get(b,d,f,o))}
        fn write8(&mut self,b:u8,d:u8,f:u8,o:u16,v:u8)->Result<(),ConfigError>{self.widths.push(8);let old=self.get(b,d,f,o);let shift=u32::from(o&3)*8;self.put(b,d,f,o,(old&!(0xff<<shift))|(u32::from(v)<<shift));Ok(())}
        fn write16(&mut self,b:u8,d:u8,f:u8,o:u16,v:u16)->Result<(),ConfigError>{self.widths.push(16);let old=self.get(b,d,f,o);let shift=u32::from(o&3)*8;self.put(b,d,f,o,(old&!(0xffff<<shift))|(u32::from(v)<<shift));Ok(())}
        fn write32(&mut self,b:u8,d:u8,f:u8,o:u16,v:u32)->Result<(),ConfigError>{self.widths.push(32);self.put(b,d,f,o,v);Ok(())}
    }

    #[test]
    fn address_and_register_widths_are_bounded() {
        assert_eq!(config_address(0x12, 31, 7, 0xfc).unwrap(), 0x8000_0000 | 0x0012_0000 | 0xf800 | 0x700 | 0xfc);
        assert_eq!(config_address(0, 32, 0, 0).unwrap_err(), ConfigError::InvalidDevice);
        assert_eq!(config_address(0, 0, 8, 0).unwrap_err(), ConfigError::InvalidDevice);
        assert_eq!(config_address(0, 0, 0, 0x100).unwrap_err(), ConfigError::InvalidOffset);
        assert_eq!(config_address(0, 0, 0, 2).unwrap_err(), ConfigError::InvalidOffset);
        let mut cfg = ConfigMechanism1::new(FakeConfigAccess::default());
        assert_eq!(cfg.write_word(0,0,0,6,0x1234), Ok(()));
        assert_eq!(cfg.write_byte(0,0,0,4,0x11), Ok(()));
        assert_eq!(cfg.write_dword(0,0,0,0x10,0xAABB_CCDD), Ok(()));
        assert_eq!(cfg.read_word(0,0,0,3), Err(ConfigError::InvalidWidth));
        assert_eq!(cfg.read_byte(0,0,0,0x100), Err(ConfigError::InvalidOffset));
        assert_eq!(cfg.into_io().widths, [16, 8, 32]);
    }

    #[test]
    fn decode_control_changes_only_the_selected_command_bit() {
        let mut backend = FakeConfigAccess::default();
        // Preserve unrelated command flags, including bus mastering, and the adjacent
        // status dword. The helper must issue only 16-bit command-register writes.
        backend.put(0, 2, 0, 0x04, 0xa5a5_0400);
        let mut cfg = ConfigMechanism1::new(backend);
        assert_eq!(
            cfg.set_decode_enabled(0, 2, 0, PciDecode::Memory, true),
            Ok(0x0402)
        );
        assert_eq!(
            cfg.set_decode_enabled(0, 2, 0, PciDecode::Io, true),
            Ok(0x0403)
        );
        assert_eq!(
            cfg.set_decode_enabled(0, 2, 0, PciDecode::Memory, false),
            Ok(0x0401)
        );
        assert_eq!(
            cfg.set_decode_enabled(0, 2, 0, PciDecode::Io, false),
            Ok(0x0400)
        );
        let backend = cfg.into_io();
        assert_eq!(backend.get(0, 2, 0, 0x04), 0xa5a5_0400);
        assert_eq!(backend.widths, [16, 16, 16, 16, 16, 16, 16, 16]);
    }

    #[test]
    fn decode_control_rejects_invalid_bdf_without_touching_config_space() {
        let mut cfg = ConfigMechanism1::new(FakeConfigAccess::default());
        assert_eq!(
            cfg.set_decode_enabled(0, 32, 0, PciDecode::Memory, true),
            Err(ConfigError::InvalidDevice)
        );
        assert!(cfg.into_io().widths.is_empty());
    }

    #[test]
    fn checked_mechanism1_adapter_drives_the_existing_hal_enumerator() {
        let mut backend=FakeConfigAccess::default();
        backend.put(0,4,0,0,(u32::from(0x5678u16)<<16)|u32::from(0x1234u16));
        backend.put(0,4,0,8,0x03000000);
        backend.put(0,4,0,0x0C,0);
        for offset in (0x10..=0x24).step_by(4) { backend.put(0,4,0,offset,0); }
        let mut config=ConfigMechanism1::new(backend);
        let mut registry=DeviceRegistry::<4>::new();
        let inventory=discover(&mut config,&mut registry).unwrap();
        assert_eq!(inventory.len(),1);
        assert_eq!(inventory.iter().next().unwrap().raw.vendor,0x1234);
        assert_eq!(registry.len(),1);
    }

    #[test]
    fn bar_decoding_rejects_reserved_and_missing_upper_half() {
        assert_eq!(decode_bar(0x1001, None).unwrap().unwrap().kind, BarKind::IoPort);
        assert_eq!(decode_bar(0x8000_0008, None).unwrap().unwrap().base, 0x8000_0000);
        assert_eq!(decode_bar(0x0000_0004, Some(1)).unwrap().unwrap().kind, BarKind::Memory64);
        assert_eq!(decode_bar(0x0000_0004, None), Err(BarError::MissingUpperDword));
        assert_eq!(decode_bar(0x0000_0006, None), Err(BarError::ReservedMemoryType));
        assert_eq!(decode_bar(u32::MAX, None), Err(BarError::AllOnesEncoding));
    }

    #[test]
    fn empty_bus_is_successful_and_does_not_register_anything() {
        let mut mock=Mock::new();
        let mut registry=DeviceRegistry::<4>::new();
        let inventory=discover(&mut mock,&mut registry).unwrap();
        assert_eq!(inventory.len(),0);
        assert_eq!(inventory.bus.kind,BusKind::Pci);
        assert_eq!(registry.len(),0);
    }

    #[test]
    fn single_function_device_is_discovered_and_registered() {
        let mut mock=Mock::new();
        add_device(&mut mock,0,5,0,0x1234,0x5678,0x030000,0);
        let mut registry=DeviceRegistry::<4>::new();
        let inventory=discover(&mut mock,&mut registry).unwrap();
        assert_eq!(inventory.len(),1);
        let descriptor=registry.get(device_id(0,5,0)).unwrap();
        assert_eq!((descriptor.vendor,descriptor.product,descriptor.revision),(0x1234,0x5678,0));
        assert_eq!(descriptor.class,DeviceClass::Display);
    }

    #[test]
    fn multifunction_and_bridge_devices_register_with_parent_identity() {
        let mut mock=Mock::new();
        add_device(&mut mock,0,1,0,0x8086,0x1234,0x060400,1);
        mock.set(0,1,0,0x18,0x0001_0100); // primary 0, secondary 1, subordinate 1
        add_device(&mut mock,1,0,0,0x144d,0xa808,0x010802,0x80);
        add_device(&mut mock,1,0,3,0x144d,0xa809,0x020000,0);
        let mut registry=DeviceRegistry::<8>::new();
        let inventory=discover(&mut mock,&mut registry).unwrap();
        assert_eq!(inventory.len(),3);
        let bridge=device_id(0,1,0);
        let child=registry.get(device_id(1,0,0)).unwrap();
        assert_eq!(child.parent,Some(bridge));
        assert_eq!(registry.get(bridge).unwrap().class,DeviceClass::Bus);
        assert_eq!(registry.get(device_id(1,0,3)).unwrap().class,DeviceClass::Network);
        assert!(registry.check_invariants());
        assert!(mock.writes.is_empty(), "discovery must not modify PCI configuration space");
    }

    #[test]
    fn malformed_bridge_parentage_is_rejected() {
        let mut mock=Mock::new();
        add_device(&mut mock,0,1,0,1,1,0x060400,1);
        mock.set(0,1,0,0x18,0x0001_0200); // primary bus does not match bus zero
        let mut registry=DeviceRegistry::<8>::new();
        assert!(matches!(discover(&mut mock,&mut registry),Err(PciError::MalformedBridge)));
        assert_eq!(registry.len(),0);
    }

    #[test]
    fn duplicate_secondary_bus_is_rejected_and_registry_capacity_is_reported() {
        let mut mock=Mock::new();
        add_device(&mut mock,0,1,0,1,1,0x060400,1);
        mock.set(0,1,0,0x18,0x0001_0100);
        add_device(&mut mock,0,2,0,1,2,0x060400,1);
        mock.set(0,2,0,0x18,0x0001_0100);
        let mut registry=DeviceRegistry::<8>::new();
        assert!(matches!(discover(&mut mock,&mut registry),Err(PciError::DuplicateSecondaryBus)));
        let mut one=Mock::new();
        add_device(&mut one,0,1,0,1,1,0x060000,0);
        add_device(&mut one,0,2,0,1,2,0x060000,0);
        let mut small=DeviceRegistry::<1>::new();
        assert!(matches!(discover(&mut one,&mut small),Err(PciError::Enumeration(hal_pci::PciError::Full))));
    }

    #[test]
    fn ecam_ranges_and_addresses_are_checked_without_mapping_memory() {
        let region = EcamRegion { base: 0x8000_0000, segment: 0, start_bus: 0, end_bus: 0x3f };
        assert_eq!(ecam_config_address(region, 2, 3, 1, 0x20).unwrap(), 0x8021_9020);
        assert_eq!(ecam_config_address(region, 0x40, 0, 0, 0), Err(EcamError::BusOutOfRange));
        assert_eq!(ecam_config_address(region, 0, 32, 0, 0), Err(EcamError::InvalidBdf));
        assert_eq!(ecam_config_address(region, 0, 0, 0, 2), Err(EcamError::InvalidOffset));
        let unaligned = EcamRegion { base: 0x8000_1000, ..region };
        assert_eq!(unaligned.validate(), Err(EcamError::InvalidRegion));
        let overflowing = EcamRegion { base: u64::MAX & !0x000F_FFFF, start_bus: 0, end_bus: 1, ..region };
        assert_eq!(overflowing.validate(), Err(EcamError::AddressOverflow));
    }

    #[test]
    fn mcfg_windows_reject_overlap_and_accept_disjoint_segments() {
        let a = EcamRegion { base: 0x8000_0000, segment: 0, start_bus: 0, end_bus: 0x3f };
        let b = EcamRegion { base: 0x8400_0000, segment: 0, start_bus: 0x40, end_bus: 0x7f };
        let good = [Some(a), Some(b)];
        assert_eq!(validate_mcfg_regions(&good, 2), Ok(()));
        let overlap = [Some(a), Some(EcamRegion { base: 0x8200_0000, segment: 0, start_bus: 0x20, end_bus: 0x4f })];
        assert_eq!(validate_mcfg_regions(&overlap, 2), Err(EcamError::Overlap));
    }

    #[test]
    fn bridge_recursion_limit_is_reported_without_registering_partial_results() {
        let mut mock=Mock::new();
        for bus in 0..9u8 {
            add_device(&mut mock,bus,0,0,1,u16::from(bus)+1,0x060400,1);
            let secondary=u32::from(bus+1);
            mock.set(bus,0,0,0x18,u32::from(bus) | (secondary<<8) | (secondary<<16));
        }
        let mut registry=DeviceRegistry::<16>::new();
        assert!(matches!(discover(&mut mock,&mut registry),Err(PciError::Enumeration(hal_pci::PciError::TooDeep))));
        assert_eq!(registry.len(),0);
    }

    #[test]
    fn failed_discovery_clears_partial_inventory_without_mutating_registry() {
        let mut mock = Mock::new();
        add_device(&mut mock, 0, 5, 0, 0x1234, 0x5678, 0x030000, 0);
        let mut registry = DeviceRegistry::<4>::new();
        let mut inventory = PciInventory::<4>::new();
        discover_into(&mut mock, &mut registry, &mut inventory).unwrap();
        assert_eq!(inventory.len(), 1);
        assert_eq!(registry.len(), 1);

        // The same hardware scan now collides with the already-registered BDF. Failure must
        // clear the caller-visible inventory and leave the existing registry unchanged.
        assert!(matches!(
            discover_into(&mut mock, &mut registry, &mut inventory),
            Err(PciError::Registry(RegistryError::Duplicate))
        ));
        assert_eq!(inventory.len(), 0);
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn preexisting_duplicate_identity_fails_before_any_new_registration() {
        let mut mock=Mock::new();
        add_device(&mut mock,0,1,0,1,1,0x060000,0);
        add_device(&mut mock,0,2,0,1,2,0x060000,0);
        let mut registry=DeviceRegistry::<4>::new();
        registry.register(DeviceDescriptor {
            id: device_id(0,1,0), parent: None, class: DeviceClass::Other,
            vendor: 1, product: 1, revision: 0, state: DeviceState::Discovered, failure: None,
        }).unwrap();
        assert!(matches!(discover(&mut mock,&mut registry),Err(PciError::Registry(RegistryError::Duplicate))));
        assert_eq!(registry.len(),1);
        assert!(registry.get(device_id(0,2,0)).is_none());
    }

    #[test]
    fn class_mapping_and_bus_qualified_identity_are_stable() {
        assert_eq!(map_device_class(1),DeviceClass::Storage);
        assert_eq!(map_device_class(2),DeviceClass::Network);
        assert_eq!(map_device_class(3),DeviceClass::Display);
        assert_eq!(map_device_class(6),DeviceClass::Bus);
        assert_eq!(map_device_class(0x0C),DeviceClass::Bus);
        assert_ne!(device_id(0,1,0),device_id(1,1,0));
        assert_ne!(device_id(0,1,0),device_id(0,1,1));
    }
}
