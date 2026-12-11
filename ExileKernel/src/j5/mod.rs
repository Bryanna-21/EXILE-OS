//! J5 read-only normalization of validated ACPI MADT facts.
//! Firmware descriptions never create live routes or prove hardware capabilities.
use crate::acpi::madt::{Madt, Polarity as AcpiPolarity, Trigger as AcpiTrigger};
use crate::j4::{
    controller_kind::ControllerKind,
    identity::{ControllerId, SourceId},
    source_kind::SourceKind,
};

pub const MAX_CPUS: usize = 64;
pub const MAX_IOAPICS: usize = 8;
pub const MAX_ISA_OVERRIDES: usize = 16;
pub const MAX_NMIS: usize = 16;
pub const ISA_IRQ_COUNT: u8 = 16;
pub const ALL_PROCESSORS: u32 = u32::MAX;
pub const HARDWARE_OPERATIONS_SUPPORTED: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ZeroGeneration,
    Capacity,
    MalformedCounts,
    InvalidLocalApicAddress,
    DuplicateProcessorUid,
    DuplicateProcessorApicId,
    DuplicateIoApicId,
    DuplicateIoApicAddress,
    DuplicateGsiBase,
    InvalidIoApicAddress,
    InvalidIsaSource,
    DuplicateIsaSource,
    DuplicateNmi,
    ConflictingNmi,
    InvalidNmiProcessor,
    InvalidNmiLint,
    IdentityCollision,
    StaleReference,
    HardwareEvidenceRequired,
}
pub type Result<T> = core::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareRef {
    pub generation: u32,
    pub identity: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalApicFact {
    pub physical_address: u64,
    pub firmware_flags: u32,
    pub address_overridden: bool,
    pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessorFact {
    pub firmware_uid: u32,
    pub apic_id: u32,
    pub enabled: bool,
    pub online_capable: bool,
    pub x2apic: bool,
    pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoApicFact {
    pub firmware_id: u8,
    pub physical_address: u32,
    pub gsi_base: u32,
    pub identity: FirmwareRef,
    /// MADT does not encode redirection-entry capacity; never inferred here.
    pub gsi_limit_exclusive: Option<u32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsaOverrideFact {
    pub source_irq: u8,
    pub gsi: u32,
    pub polarity: AcpiPolarity,
    pub trigger: AcpiTrigger,
    pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NmiFact {
    pub processor_uid: u32,
    pub lint: u8,
    pub polarity: AcpiPolarity,
    pub trigger: AcpiTrigger,
    pub identity: FirmwareRef,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GsiKnowledge {
    NoFirmwareCandidate,
    CandidateOnly { controller: FirmwareRef },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareAdmission {
    EvidenceRequired,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J4ControllerCandidate {
    pub id: ControllerId,
    pub kind: ControllerKind,
    /// Always None for firmware-only discovery.
    pub verified_capabilities: Option<crate::j4::capabilities::Capabilities>,
    pub hardware_admission: HardwareAdmission,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct J4SourceCandidate {
    pub id: SourceId,
    pub kind: SourceKind,
    pub source_irq: u8,
    pub gsi: u32,
    pub polarity: AcpiPolarity,
    pub trigger: AcpiTrigger,
    pub hardware_admission: HardwareAdmission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Catalogue {
    generation: u32,
    local_apic: LocalApicFact,
    processors: [Option<ProcessorFact>; MAX_CPUS],
    processor_count: usize,
    ioapics: [Option<IoApicFact>; MAX_IOAPICS],
    ioapic_count: usize,
    overrides: [Option<IsaOverrideFact>; MAX_ISA_OVERRIDES],
    override_count: usize,
    nmis: [Option<NmiFact>; MAX_NMIS],
    nmi_count: usize,
    unsupported_entries: u32,
}
impl Catalogue {
    pub const fn empty(generation: u32) -> Self {
        Self {
            generation,
            local_apic: LocalApicFact {
                physical_address: 0,
                firmware_flags: 0,
                address_overridden: false,
                identity: FirmwareRef {
                    generation: 0,
                    identity: 0,
                },
            },
            processors: [None; MAX_CPUS],
            processor_count: 0,
            ioapics: [None; MAX_IOAPICS],
            ioapic_count: 0,
            overrides: [None; MAX_ISA_OVERRIDES],
            override_count: 0,
            nmis: [None; MAX_NMIS],
            nmi_count: 0,
            unsupported_entries: 0,
        }
    }
    pub const fn generation(&self) -> u32 {
        self.generation
    }
    pub const fn local_apic(&self) -> LocalApicFact {
        self.local_apic
    }
    pub fn processors(&self) -> &[Option<ProcessorFact>] {
        &self.processors[..self.processor_count]
    }
    pub fn ioapics(&self) -> &[Option<IoApicFact>] {
        &self.ioapics[..self.ioapic_count]
    }
    pub fn overrides(&self) -> &[Option<IsaOverrideFact>] {
        &self.overrides[..self.override_count]
    }
    pub fn nmis(&self) -> &[Option<NmiFact>] {
        &self.nmis[..self.nmi_count]
    }
    pub const fn unsupported_entries(&self) -> u32 {
        self.unsupported_entries
    }

    pub fn from_madt(madt: &Madt, generation: u32) -> Result<Self> {
        if generation == 0 {
            return Err(Error::ZeroGeneration);
        }
        if madt.cpu_count > madt.cpus.len()
            || madt.ioapic_count > madt.ioapics.len()
            || madt.override_count > madt.overrides.len()
            || madt.nmi_count > madt.nmis.len()
        {
            return Err(Error::MalformedCounts);
        }
        if madt.lapic_address == 0 || madt.lapic_address & 0xfff != 0 {
            return Err(Error::InvalidLocalApicAddress);
        }
        let mut out = Self::empty(generation);
        out.local_apic = LocalApicFact {
            physical_address: madt.lapic_address,
            firmware_flags: madt.flags,
            address_overridden: madt.lapic_address_overridden,
            identity: make_ref(generation, 0, madt.lapic_address, madt.flags as u64),
        };
        for cpu in madt.cpus() {
            if out
                .processors()
                .iter()
                .flatten()
                .any(|x| x.firmware_uid == cpu.acpi_id)
            {
                return Err(Error::DuplicateProcessorUid);
            }
            if out
                .processors()
                .iter()
                .flatten()
                .any(|x| x.apic_id == cpu.apic_id)
            {
                return Err(Error::DuplicateProcessorApicId);
            }
            let identity = make_ref(generation, 1, cpu.acpi_id as u64, cpu.apic_id as u64);
            if out.identity_exists(identity) {
                return Err(Error::IdentityCollision);
            }
            push(
                &mut out.processors,
                &mut out.processor_count,
                ProcessorFact {
                    firmware_uid: cpu.acpi_id,
                    apic_id: cpu.apic_id,
                    enabled: cpu.enabled,
                    online_capable: cpu.online_capable,
                    x2apic: cpu.x2apic,
                    identity,
                },
            )?;
        }
        for io in madt.ioapics() {
            if io.address == 0 || io.address & 3 != 0 {
                return Err(Error::InvalidIoApicAddress);
            }
            if out
                .ioapics()
                .iter()
                .flatten()
                .any(|x| x.firmware_id == io.id)
            {
                return Err(Error::DuplicateIoApicId);
            }
            if out
                .ioapics()
                .iter()
                .flatten()
                .any(|x| x.physical_address == io.address)
            {
                return Err(Error::DuplicateIoApicAddress);
            }
            if out
                .ioapics()
                .iter()
                .flatten()
                .any(|x| x.gsi_base == io.gsi_base)
            {
                return Err(Error::DuplicateGsiBase);
            }
            let identity = make_ref(generation, 2, io.id as u64, io.gsi_base as u64);
            if out.identity_exists(identity) {
                return Err(Error::IdentityCollision);
            }
            push(
                &mut out.ioapics,
                &mut out.ioapic_count,
                IoApicFact {
                    firmware_id: io.id,
                    physical_address: io.address,
                    gsi_base: io.gsi_base,
                    identity,
                    gsi_limit_exclusive: None,
                },
            )?;
        }
        for item in madt.overrides() {
            if item.bus != 0 {
                continue;
            }
            if item.source >= ISA_IRQ_COUNT {
                return Err(Error::InvalidIsaSource);
            }
            if out
                .overrides()
                .iter()
                .flatten()
                .any(|x| x.source_irq == item.source)
            {
                return Err(Error::DuplicateIsaSource);
            }
            let identity = make_ref(generation, 3, item.source as u64, item.gsi as u64);
            if out.identity_exists(identity) {
                return Err(Error::IdentityCollision);
            }
            push(
                &mut out.overrides,
                &mut out.override_count,
                IsaOverrideFact {
                    source_irq: item.source,
                    gsi: item.gsi,
                    polarity: item.polarity.unwrap_or(AcpiPolarity::ActiveHigh),
                    trigger: item.trigger.unwrap_or(AcpiTrigger::Edge),
                    identity,
                },
            )?;
        }
        for item in madt.nmis() {
            if item.lint > 1 {
                return Err(Error::InvalidNmiLint);
            }
            if item.acpi_id != ALL_PROCESSORS
                && !madt.cpus().iter().any(|cpu| cpu.acpi_id == item.acpi_id)
            {
                return Err(Error::InvalidNmiProcessor);
            }
            if let Some(old) = out
                .nmis()
                .iter()
                .flatten()
                .find(|x| x.processor_uid == item.acpi_id && x.lint == item.lint)
            {
                return Err(
                    if old.polarity == item.polarity.unwrap_or(AcpiPolarity::ActiveHigh)
                        && old.trigger == item.trigger.unwrap_or(AcpiTrigger::Edge)
                    {
                        Error::DuplicateNmi
                    } else {
                        Error::ConflictingNmi
                    },
                );
            }
            let identity = make_ref(generation, 4, item.acpi_id as u64, item.lint as u64);
            if out.identity_exists(identity) {
                return Err(Error::IdentityCollision);
            }
            push(
                &mut out.nmis,
                &mut out.nmi_count,
                NmiFact {
                    processor_uid: item.acpi_id,
                    lint: item.lint,
                    polarity: item.polarity.unwrap_or(AcpiPolarity::ActiveHigh),
                    trigger: item.trigger.unwrap_or(AcpiTrigger::Edge),
                    identity,
                },
            )?;
        }
        out.unsupported_entries = madt.unsupported_entries;
        Ok(out)
    }

    fn identity_exists(&self, id: FirmwareRef) -> bool {
        self.local_apic.identity == id
            || self.processors().iter().flatten().any(|x| x.identity == id)
            || self.ioapics().iter().flatten().any(|x| x.identity == id)
            || self.overrides().iter().flatten().any(|x| x.identity == id)
            || self.nmis().iter().flatten().any(|x| x.identity == id)
    }

    /// Firmware-only candidate; MADT GSI base does not prove controller coverage.
    pub fn gsi_candidate(&self, gsi: u32) -> GsiKnowledge {
        let mut best: Option<&IoApicFact> = None;
        for io in self.ioapics().iter().flatten() {
            if io.gsi_base <= gsi && best.map_or(true, |old| io.gsi_base > old.gsi_base) {
                best = Some(io);
            }
        }
        match best {
            Some(io) => GsiKnowledge::CandidateOnly {
                controller: io.identity,
            },
            None => GsiKnowledge::NoFirmwareCandidate,
        }
    }
    pub fn j4_local_apic_candidate(&self) -> J4ControllerCandidate {
        J4ControllerCandidate {
            id: ControllerId(self.local_apic.identity.identity),
            kind: ControllerKind::LocalApic,
            verified_capabilities: None,
            hardware_admission: HardwareAdmission::EvidenceRequired,
        }
    }
    pub fn j4_ioapic_candidate(&self, io: &IoApicFact) -> Result<J4ControllerCandidate> {
        self.validate_ref(io.identity)?;
        let stored = self
            .ioapics()
            .iter()
            .flatten()
            .find(|x| x.identity == io.identity)
            .ok_or(Error::StaleReference)?;
        if stored != io {
            return Err(Error::StaleReference);
        }
        Ok(J4ControllerCandidate {
            id: ControllerId(io.identity.identity),
            kind: ControllerKind::IoApic,
            verified_capabilities: None,
            hardware_admission: HardwareAdmission::EvidenceRequired,
        })
    }
    pub fn j4_source_candidate(&self, source: &IsaOverrideFact) -> Result<J4SourceCandidate> {
        self.validate_ref(source.identity)?;
        let stored = self
            .overrides()
            .iter()
            .flatten()
            .find(|x| x.identity == source.identity)
            .ok_or(Error::StaleReference)?;
        if stored != source {
            return Err(Error::StaleReference);
        }
        self.j4_isa_source_candidate(source.source_irq)
            .ok_or(Error::InvalidIsaSource)
    }
    /// Describes every ISA IRQ, applying the firmware override or the ISA default.
    pub fn j4_isa_source_candidate(&self, irq: u8) -> Option<J4SourceCandidate> {
        if irq >= ISA_IRQ_COUNT {
            return None;
        }
        let override_fact = self
            .overrides()
            .iter()
            .flatten()
            .find(|x| x.source_irq == irq);
        let (gsi, polarity, trigger) = match override_fact {
            Some(x) => (x.gsi, x.polarity, x.trigger),
            None => (irq as u32, AcpiPolarity::ActiveHigh, AcpiTrigger::Edge),
        };
        let identity = make_ref(self.generation, 5, irq as u64, gsi as u64);
        Some(J4SourceCandidate {
            id: SourceId(identity.identity),
            kind: SourceKind::LegacyLine,
            source_irq: irq,
            gsi,
            polarity,
            trigger,
            hardware_admission: HardwareAdmission::EvidenceRequired,
        })
    }
    pub fn validate_ref(&self, reference: FirmwareRef) -> Result<()> {
        if reference.generation != self.generation {
            return Err(Error::StaleReference);
        }
        if self.identity_exists(reference) {
            Ok(())
        } else {
            Err(Error::StaleReference)
        }
    }
}
fn push<T: Copy, const N: usize>(
    array: &mut [Option<T>; N],
    count: &mut usize,
    value: T,
) -> Result<()> {
    if *count >= N {
        return Err(Error::Capacity);
    }
    array[*count] = Some(value);
    *count += 1;
    Ok(())
}
fn make_ref(generation: u32, domain: u8, a: u64, b: u64) -> FirmwareRef {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in [domain]
        .into_iter()
        .chain(a.to_le_bytes())
        .chain(b.to_le_bytes())
    {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    FirmwareRef {
        generation,
        identity: hash,
    }
}
pub fn require_hardware_evidence(_: &J4ControllerCandidate) -> Result<()> {
    Err(Error::HardwareEvidenceRequired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acpi::madt::{CpuEntry, IoApicEntry, LapicNmi, SourceOverride};
    fn fixture() -> Madt {
        Madt {
            lapic_address: 0xfee0_0000,
            flags: 0,
            lapic_address_overridden: false,
            cpus: [CpuEntry::EMPTY; MAX_CPUS],
            cpu_count: 0,
            ioapics: [IoApicEntry::EMPTY; MAX_IOAPICS],
            ioapic_count: 0,
            overrides: [SourceOverride::EMPTY; MAX_ISA_OVERRIDES],
            override_count: 0,
            nmis: [LapicNmi::EMPTY; MAX_NMIS],
            nmi_count: 0,
            unsupported_entries: 0,
        }
    }
    #[test]
    fn normalizes_actual_parsed_madt_table() {
        use crate::acpi::testutil::{FakeMem, sdt};
        let mut body = Vec::new();
        body.extend_from_slice(&0xfee0_0000u32.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&[0, 8, 3, 7, 1, 0, 0, 0]);
        let mut io = vec![1, 12, 2, 0];
        io.extend_from_slice(&0xfec0_0000u32.to_le_bytes());
        io.extend_from_slice(&24u32.to_le_bytes());
        body.extend_from_slice(&io);
        let mut iso = vec![2, 10, 0, 5];
        iso.extend_from_slice(&9u32.to_le_bytes());
        iso.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&iso);
        body.extend_from_slice(&[4, 6, 0xff, 0, 0, 1]);
        let mut memory = FakeMem::default();
        memory.put(0x4000, &sdt(b"APIC", 5, &body));
        let parsed = crate::acpi::madt::parse_madt(&memory, 0x4000).unwrap();
        let catalogue = Catalogue::from_madt(&parsed, 41).unwrap();
        assert_eq!(catalogue.processors()[0].unwrap().firmware_uid, 3);
        assert_eq!(catalogue.ioapics()[0].unwrap().gsi_base, 24);
        assert_eq!(catalogue.j4_isa_source_candidate(5).unwrap().gsi, 9);
        assert_eq!(catalogue.nmis()[0].unwrap().processor_uid, ALL_PROCESSORS);
        assert_eq!(catalogue.ioapics()[0].unwrap().gsi_limit_exclusive, None);
    }
    #[test]
    fn rejects_zero_generation() {
        assert_eq!(
            Catalogue::from_madt(&fixture(), 0),
            Err(Error::ZeroGeneration)
        );
    }
    #[test]
    fn rejects_out_of_bounds_firmware_counts() {
        let mut m = fixture();
        m.cpu_count = MAX_CPUS + 1;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::MalformedCounts));
    }
    #[test]
    fn rejects_unaligned_local_apic() {
        let mut m = fixture();
        m.lapic_address = 0xfee0_0001;
        assert_eq!(
            Catalogue::from_madt(&m, 1),
            Err(Error::InvalidLocalApicAddress)
        );
    }
    #[test]
    fn retains_local_apic_firmware_facts() {
        let c = Catalogue::from_madt(&fixture(), 7).unwrap();
        assert_eq!(c.local_apic().physical_address, 0xfee0_0000);
        assert_eq!(c.j4_local_apic_candidate().verified_capabilities, None);
    }
    #[test]
    fn duplicate_processor_uid_is_rejected() {
        let mut m = fixture();
        m.cpus[0] = CpuEntry {
            acpi_id: 1,
            apic_id: 2,
            enabled: true,
            online_capable: false,
            x2apic: false,
        };
        m.cpu_count = 1;
        m.cpus[1] = CpuEntry {
            acpi_id: 1,
            apic_id: 3,
            enabled: true,
            online_capable: false,
            x2apic: false,
        };
        m.cpu_count = 2;
        assert_eq!(
            Catalogue::from_madt(&m, 1),
            Err(Error::DuplicateProcessorUid)
        );
    }
    #[test]
    fn duplicate_processor_apic_id_is_rejected() {
        let mut m = fixture();
        m.cpus[0] = CpuEntry {
            acpi_id: 1,
            apic_id: 2,
            enabled: true,
            online_capable: false,
            x2apic: false,
        };
        m.cpu_count = 1;
        m.cpus[1] = CpuEntry {
            acpi_id: 2,
            apic_id: 2,
            enabled: true,
            online_capable: false,
            x2apic: false,
        };
        m.cpu_count = 2;
        assert_eq!(
            Catalogue::from_madt(&m, 1),
            Err(Error::DuplicateProcessorApicId)
        );
    }
    #[test]
    fn j4_ioapic_adapter_rejects_forged_firmware_fact() {
        let mut m = fixture();
        m.ioapics[0] = IoApicEntry {
            id: 2,
            address: 0xfec0_0000,
            gsi_base: 0,
        };
        m.ioapic_count = 1;
        let c = Catalogue::from_madt(&m, 1).unwrap();
        let mut forged = c.ioapics()[0].unwrap();
        forged.physical_address = 0xfec0_1000;
        assert_eq!(c.j4_ioapic_candidate(&forged), Err(Error::StaleReference));
    }
    #[test]
    fn j4_source_adapter_rejects_forged_firmware_fact() {
        let mut m = fixture();
        m.overrides[0] = SourceOverride {
            bus: 0,
            source: 5,
            gsi: 9,
            polarity: None,
            trigger: None,
        };
        m.override_count = 1;
        let c = Catalogue::from_madt(&m, 1).unwrap();
        let mut forged = c.overrides()[0].unwrap();
        forged.gsi = 10;
        assert_eq!(c.j4_source_candidate(&forged), Err(Error::StaleReference));
    }
    #[test]
    fn ioapic_duplicate_firmware_id_is_rejected() {
        let mut m = fixture();
        m.ioapics[0] = IoApicEntry {
            id: 2,
            address: 0xfec0_0000,
            gsi_base: 0,
        };
        m.ioapics[1] = IoApicEntry {
            id: 2,
            address: 0xfec0_1000,
            gsi_base: 24,
        };
        m.ioapic_count = 2;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::DuplicateIoApicId));
    }
    #[test]
    fn ioapic_duplicate_physical_address_is_rejected() {
        let mut m = fixture();
        m.ioapics[0] = IoApicEntry {
            id: 2,
            address: 0xfec0_0000,
            gsi_base: 0,
        };
        m.ioapics[1] = IoApicEntry {
            id: 3,
            address: 0xfec0_0000,
            gsi_base: 24,
        };
        m.ioapic_count = 2;
        assert_eq!(
            Catalogue::from_madt(&m, 1),
            Err(Error::DuplicateIoApicAddress)
        );
    }
    #[test]
    fn ioapic_invalid_address_is_rejected() {
        let mut m = fixture();
        m.ioapics[0] = IoApicEntry {
            id: 2,
            address: 0xfec0_0002,
            gsi_base: 0,
        };
        m.ioapic_count = 1;
        assert_eq!(
            Catalogue::from_madt(&m, 1),
            Err(Error::InvalidIoApicAddress)
        );
    }
    #[test]
    fn ioapic_duplicate_gsi_base_is_rejected() {
        let mut m = fixture();
        m.ioapics[0] = IoApicEntry {
            id: 1,
            address: 0xfec0_0000,
            gsi_base: 0,
        };
        m.ioapics[1] = IoApicEntry {
            id: 2,
            address: 0xfec0_1000,
            gsi_base: 0,
        };
        m.ioapic_count = 2;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::DuplicateGsiBase));
    }
    #[test]
    fn ioapic_gsi_capacity_remains_unknown() {
        let mut m = fixture();
        m.ioapics[0] = IoApicEntry {
            id: 1,
            address: 0xfec0_0000,
            gsi_base: 32,
        };
        m.ioapic_count = 1;
        let c = Catalogue::from_madt(&m, 1).unwrap();
        assert_eq!(c.ioapics()[0].unwrap().gsi_limit_exclusive, None);
        assert!(matches!(
            c.gsi_candidate(u32::MAX),
            GsiKnowledge::CandidateOnly { .. }
        ));
    }
    #[test]
    fn isa_override_defaults_are_normalized() {
        let mut m = fixture();
        m.overrides[0] = SourceOverride {
            bus: 0,
            source: 1,
            gsi: 9,
            polarity: None,
            trigger: None,
        };
        m.override_count = 1;
        let c = Catalogue::from_madt(&m, 1).unwrap();
        let s = c.j4_isa_source_candidate(1).unwrap();
        assert_eq!(s.gsi, 9);
        assert_eq!(s.polarity, AcpiPolarity::ActiveHigh);
        assert_eq!(s.trigger, AcpiTrigger::Edge);
    }
    #[test]
    fn override_and_normalized_isa_candidate_share_identity() {
        let mut m = fixture();
        m.overrides[0] = SourceOverride {
            bus: 0,
            source: 5,
            gsi: 9,
            polarity: None,
            trigger: None,
        };
        m.override_count = 1;
        let c = Catalogue::from_madt(&m, 1).unwrap();
        let override_fact = c.overrides()[0].unwrap();
        assert_eq!(
            c.j4_source_candidate(&override_fact).unwrap(),
            c.j4_isa_source_candidate(5).unwrap()
        );
    }
    #[test]
    fn rejects_isa_source_outside_isa_range() {
        let mut m = fixture();
        m.overrides[0] = SourceOverride {
            bus: 0,
            source: 16,
            gsi: 9,
            polarity: None,
            trigger: None,
        };
        m.override_count = 1;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::InvalidIsaSource));
    }
    #[test]
    fn duplicate_nmi_is_rejected() {
        let mut m = fixture();
        m.cpus[0] = CpuEntry {
            acpi_id: 4,
            apic_id: 4,
            enabled: true,
            online_capable: false,
            x2apic: false,
        };
        m.cpu_count = 1;
        m.nmis[0] = LapicNmi {
            acpi_id: 4,
            lint: 1,
            polarity: None,
            trigger: None,
        };
        m.nmis[1] = m.nmis[0];
        m.nmi_count = 2;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::DuplicateNmi));
    }
    #[test]
    fn conflicting_nmi_is_rejected() {
        let mut m = fixture();
        m.cpus[0] = CpuEntry {
            acpi_id: 4,
            apic_id: 4,
            enabled: true,
            online_capable: false,
            x2apic: false,
        };
        m.cpu_count = 1;
        m.nmis[0] = LapicNmi {
            acpi_id: 4,
            lint: 1,
            polarity: None,
            trigger: None,
        };
        m.nmis[1] = LapicNmi {
            acpi_id: 4,
            lint: 1,
            polarity: Some(AcpiPolarity::ActiveLow),
            trigger: None,
        };
        m.nmi_count = 2;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::ConflictingNmi));
    }
    #[test]
    fn rejects_nmi_for_unknown_processor() {
        let mut m = fixture();
        m.nmis[0] = LapicNmi {
            acpi_id: 99,
            lint: 0,
            polarity: None,
            trigger: None,
        };
        m.nmi_count = 1;
        assert_eq!(Catalogue::from_madt(&m, 1), Err(Error::InvalidNmiProcessor));
    }
    #[test]
    fn nmi_all_processors_sentinel_is_preserved() {
        let mut m = fixture();
        m.nmis[0] = LapicNmi {
            acpi_id: ALL_PROCESSORS,
            lint: 0,
            polarity: None,
            trigger: None,
        };
        m.nmi_count = 1;
        let c = Catalogue::from_madt(&m, 1).unwrap();
        assert_eq!(c.nmis()[0].unwrap().processor_uid, ALL_PROCESSORS);
    }
    #[test]
    fn catalogue_capacity_is_bounded() {
        let mut c = Catalogue::empty(1);
        let mut a = [None; 1];
        let mut n = 1;
        assert_eq!(push(&mut a, &mut n, 7), Err(Error::Capacity));
        let _ = &mut c;
    }
    #[test]
    fn generation_stales_old_references() {
        let c = Catalogue::from_madt(&fixture(), 7).unwrap();
        assert_eq!(
            c.validate_ref(FirmwareRef {
                generation: 8,
                identity: 1
            }),
            Err(Error::StaleReference)
        );
    }
    #[test]
    fn default_isa_candidate_is_available_without_override() {
        let c = Catalogue::from_madt(&fixture(), 2).unwrap();
        let s = c.j4_isa_source_candidate(5).unwrap();
        assert_eq!(s.gsi, 5);
        assert_eq!(s.polarity, AcpiPolarity::ActiveHigh);
    }
    #[test]
    fn invalid_isa_candidate_is_not_constructed() {
        let c = Catalogue::from_madt(&fixture(), 2).unwrap();
        assert!(c.j4_isa_source_candidate(16).is_none());
    }
    #[test]
    fn hardware_evidence_is_always_required() {
        let c = Catalogue::from_madt(&fixture(), 2).unwrap();
        let d = c.j4_local_apic_candidate();
        assert_eq!(
            require_hardware_evidence(&d),
            Err(Error::HardwareEvidenceRequired)
        );
    }
}
