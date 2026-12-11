//! J5 read-only normalization of validated ACPI MADT facts.
//! Firmware descriptions never create live routes or prove hardware capabilities.
use crate::acpi::madt::{Madt, Polarity as AcpiPolarity, Trigger as AcpiTrigger};
use crate::j4::{controller_kind::ControllerKind, identity::{ControllerId, SourceId}, source_kind::SourceKind};

pub const MAX_CPUS: usize = 64;
pub const MAX_IOAPICS: usize = 8;
pub const MAX_ISA_OVERRIDES: usize = 16;
pub const MAX_NMIS: usize = 16;
pub const ALL_PROCESSORS: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ZeroGeneration, Capacity, DuplicateProcessorUid, DuplicateIoApicId,
    DuplicateIoApicAddress, DuplicateGsiBase, InvalidIoApicAddress,
    DuplicateIsaSource, InvalidNmiProcessor, InvalidNmiLint, StaleReference,
    HardwareEvidenceRequired,
}
pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareRef { pub generation: u32, pub identity: u64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessorFact {
    pub firmware_uid: u32, pub apic_id: u32, pub enabled: bool,
    pub online_capable: bool, pub x2apic: bool, pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoApicFact {
    pub firmware_id: u8, pub physical_address: u32, pub gsi_base: u32,
    pub identity: FirmwareRef,
    // MADT does not encode redirection-entry capacity.
    pub gsi_limit_exclusive: Option<u32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsaOverrideFact {
    pub source_irq: u8, pub gsi: u32, pub polarity: AcpiPolarity,
    pub trigger: AcpiTrigger, pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NmiFact {
    pub processor_uid: u32, pub lint: u8, pub polarity: AcpiPolarity,
    pub trigger: AcpiTrigger, pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GsiKnowledge { NoFirmwareCandidate, CandidateOnly { controller: FirmwareRef }, Ambiguous }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareAdmission { EvidenceRequired }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J4ControllerCandidate {
    pub id: ControllerId, pub kind: ControllerKind,
    pub verified_capabilities: Option<crate::j4::capabilities::Capabilities>,
    pub hardware_admission: HardwareAdmission,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J4SourceCandidate {
    pub id: SourceId, pub kind: SourceKind, pub gsi: u32,
    pub polarity: AcpiPolarity, pub trigger: AcpiTrigger,
    pub hardware_admission: HardwareAdmission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Catalogue {
    generation: u32,
    processors: [Option<ProcessorFact>; MAX_CPUS], processor_count: usize,
    ioapics: [Option<IoApicFact>; MAX_IOAPICS], ioapic_count: usize,
    overrides: [Option<IsaOverrideFact>; MAX_ISA_OVERRIDES], override_count: usize,
    nmis: [Option<NmiFact>; MAX_NMIS], nmi_count: usize,
    unsupported_entries: u32,
}
impl Catalogue {
    pub const fn empty(generation: u32) -> Self {
        Self { generation, processors: [None; MAX_CPUS], processor_count: 0,
            ioapics: [None; MAX_IOAPICS], ioapic_count: 0,
            overrides: [None; MAX_ISA_OVERRIDES], override_count: 0,
            nmis: [None; MAX_NMIS], nmi_count: 0, unsupported_entries: 0 }
    }
    pub const fn generation(&self) -> u32 { self.generation }
    pub fn processors(&self) -> &[Option<ProcessorFact>] { &self.processors[..self.processor_count] }
    pub fn ioapics(&self) -> &[Option<IoApicFact>] { &self.ioapics[..self.ioapic_count] }
    pub fn overrides(&self) -> &[Option<IsaOverrideFact>] { &self.overrides[..self.override_count] }
    pub fn nmis(&self) -> &[Option<NmiFact>] { &self.nmis[..self.nmi_count] }
    pub const fn unsupported_entries(&self) -> u32 { self.unsupported_entries }

    pub fn from_madt(madt: &Madt, generation: u32) -> Result<Self> {
        if generation == 0 { return Err(Error::ZeroGeneration); }
        let mut out = Self::empty(generation);
        for cpu in madt.cpus() {
            if out.processors().iter().flatten().any(|x| x.firmware_uid == cpu.acpi_id) {
                return Err(Error::DuplicateProcessorUid);
            }
            push(&mut out.processors, &mut out.processor_count, ProcessorFact {
                firmware_uid: cpu.acpi_id, apic_id: cpu.apic_id, enabled: cpu.enabled,
                online_capable: cpu.online_capable, x2apic: cpu.x2apic,
                identity: make_ref(generation, 1, cpu.acpi_id as u64, cpu.apic_id as u64),
            })?;
        }
        for io in madt.ioapics() {
            if io.address == 0 || io.address & 3 != 0 { return Err(Error::InvalidIoApicAddress); }
            if out.ioapics().iter().flatten().any(|x| x.firmware_id == io.id) { return Err(Error::DuplicateIoApicId); }
            if out.ioapics().iter().flatten().any(|x| x.physical_address == io.address) { return Err(Error::DuplicateIoApicAddress); }
            if out.ioapics().iter().flatten().any(|x| x.gsi_base == io.gsi_base) { return Err(Error::DuplicateGsiBase); }
            push(&mut out.ioapics, &mut out.ioapic_count, IoApicFact {
                firmware_id: io.id, physical_address: io.address, gsi_base: io.gsi_base,
                identity: make_ref(generation, 2, io.id as u64, io.gsi_base as u64),
                gsi_limit_exclusive: None,
            })?;
        }
        for item in madt.overrides() {
            if item.bus != 0 { continue; }
            if out.overrides().iter().flatten().any(|x| x.source_irq == item.source) {
                return Err(Error::DuplicateIsaSource);
            }
            push(&mut out.overrides, &mut out.override_count, IsaOverrideFact {
                source_irq: item.source, gsi: item.gsi,
                polarity: item.polarity.unwrap_or(AcpiPolarity::ActiveHigh),
                trigger: item.trigger.unwrap_or(AcpiTrigger::Edge),
                identity: make_ref(generation, 3, item.source as u64, item.gsi as u64),
            })?;
        }
        for item in madt.nmis() {
            if item.lint > 1 { return Err(Error::InvalidNmiLint); }
            if item.acpi_id != ALL_PROCESSORS && !madt.cpus().iter().any(|cpu| cpu.acpi_id == item.acpi_id) {
                return Err(Error::InvalidNmiProcessor);
            }
            push(&mut out.nmis, &mut out.nmi_count, NmiFact {
                processor_uid: item.acpi_id, lint: item.lint,
                polarity: item.polarity.unwrap_or(AcpiPolarity::ActiveHigh),
                trigger: item.trigger.unwrap_or(AcpiTrigger::Edge),
                identity: make_ref(generation, 4, item.acpi_id as u64, item.lint as u64),
            })?;
        }
        out.unsupported_entries = madt.unsupported_entries;
        Ok(out)
    }

    // A candidate only: a GSI base does not prove that an IOAPIC covers the GSI.
    pub fn gsi_candidate(&self, gsi: u32) -> GsiKnowledge {
        let mut best: Option<&IoApicFact> = None;
        for io in self.ioapics().iter().flatten() {
            if io.gsi_base <= gsi && best.map_or(true, |old| io.gsi_base > old.gsi_base) { best = Some(io); }
        }
        match best { Some(io) => GsiKnowledge::CandidateOnly { controller: io.identity }, None => GsiKnowledge::NoFirmwareCandidate }
    }
    pub fn j4_controller_candidate(&self, io: &IoApicFact) -> J4ControllerCandidate {
        J4ControllerCandidate { id: ControllerId(io.identity.identity), kind: ControllerKind::IoApic,
            verified_capabilities: None, hardware_admission: HardwareAdmission::EvidenceRequired }
    }
    pub fn j4_source_candidate(&self, source: &IsaOverrideFact) -> J4SourceCandidate {
        J4SourceCandidate { id: SourceId(source.identity.identity), kind: SourceKind::LegacyLine,
            gsi: source.gsi, polarity: source.polarity, trigger: source.trigger,
            hardware_admission: HardwareAdmission::EvidenceRequired }
    }
    pub fn validate_ref(&self, reference: FirmwareRef) -> Result<()> {
        if reference.generation != self.generation { return Err(Error::StaleReference); }
        let found = self.processors().iter().flatten().any(|x| x.identity == reference)
            || self.ioapics().iter().flatten().any(|x| x.identity == reference)
            || self.overrides().iter().flatten().any(|x| x.identity == reference)
            || self.nmis().iter().flatten().any(|x| x.identity == reference);
        if found { Ok(()) } else { Err(Error::StaleReference) }
    }
}
fn push<T: Copy, const N: usize>(array: &mut [Option<T>; N], count: &mut usize, value: T) -> Result<()> {
    if *count >= N { return Err(Error::Capacity); }
    array[*count] = Some(value); *count += 1; Ok(())
}
fn make_ref(generation: u32, domain: u8, a: u64, b: u64) -> FirmwareRef {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in [domain].into_iter().chain(a.to_le_bytes()).chain(b.to_le_bytes()) {
        hash ^= byte as u64; hash = hash.wrapping_mul(0x100000001b3);
    }
    FirmwareRef { generation, identity: hash }
}
pub fn require_hardware_evidence(_: &J4ControllerCandidate) -> Result<()> {
    Err(Error::HardwareEvidenceRequired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acpi::madt::{CpuEntry, IoApicEntry, SourceOverride, LapicNmi};
    fn fixture() -> Madt {
        Madt { lapic_address: 0xfee0_0000, flags: 0, lapic_address_overridden: false,
            cpus: [CpuEntry::EMPTY; MAX_CPUS], cpu_count: 0,
            ioapics: [IoApicEntry::EMPTY; MAX_IOAPICS], ioapic_count: 0,
            overrides: [SourceOverride::EMPTY; MAX_ISA_OVERRIDES], override_count: 0,
            nmis: [LapicNmi::EMPTY; MAX_NMIS], nmi_count: 0, unsupported_entries: 0 }
    }
    #[test] fn rejects_zero_generation() { assert_eq!(Catalogue::from_madt(&fixture(), 0), Err(Error::ZeroGeneration)); }
    #[test] fn catalogue_is_fixed_capacity_and_read_only() {
        let c = Catalogue::from_madt(&fixture(), 7).unwrap();
        assert_eq!(c.generation(), 7); assert!(c.processors().is_empty()); assert!(c.ioapics().is_empty());
        assert_eq!(c.gsi_candidate(0), GsiKnowledge::NoFirmwareCandidate);
    }
    #[test] fn rejects_stale_generation_reference() {
        let c = Catalogue::from_madt(&fixture(), 7).unwrap();
        assert_eq!(c.validate_ref(FirmwareRef { generation: 8, identity: 1 }), Err(Error::StaleReference));
    }
}
