//! Read-only bridge from normalized J5 firmware facts into J4 admission candidates.
//!
//! This creates a bounded plan only. It does not register controllers, authorize routes,
//! infer IOAPIC redirection capacity, assert verified capabilities, or touch hardware.
use super::j5::{
    Catalogue, Error as J5Error, HardwareAdmission, ISA_IRQ_COUNT, J4ControllerCandidate,
    J4SourceCandidate, MAX_IOAPICS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeError {
    Firmware(J5Error),
    Capacity,
    HardwareEvidenceRequired,
}

pub struct J4FirmwarePlan<'a> {
    catalogue: &'a Catalogue,
    local_apic: J4ControllerCandidate,
    ioapics: [Option<J4ControllerCandidate>; MAX_IOAPICS],
    ioapic_count: usize,
    sources: [Option<J4SourceCandidate>; ISA_IRQ_COUNT as usize],
    source_count: usize,
}

impl<'a> J4FirmwarePlan<'a> {
    pub fn from_catalogue(catalogue: &'a Catalogue) -> Result<Self, BridgeError> {
        let local_apic = catalogue.j4_local_apic_candidate();
        if local_apic.verified_capabilities.is_some()
            || local_apic.hardware_admission != HardwareAdmission::EvidenceRequired
        {
            return Err(BridgeError::HardwareEvidenceRequired);
        }

        let mut ioapics = [None; MAX_IOAPICS];
        let mut ioapic_count = 0usize;
        for fact in catalogue.ioapics().iter().flatten() {
            if ioapic_count >= MAX_IOAPICS {
                return Err(BridgeError::Capacity);
            }
            let candidate = catalogue
                .j4_ioapic_candidate(fact)
                .map_err(BridgeError::Firmware)?;
            if candidate.verified_capabilities.is_some()
                || candidate.hardware_admission != HardwareAdmission::EvidenceRequired
            {
                return Err(BridgeError::HardwareEvidenceRequired);
            }
            ioapics[ioapic_count] = Some(candidate);
            ioapic_count += 1;
        }

        let mut sources = [None; ISA_IRQ_COUNT as usize];
        let mut source_count = 0usize;
        for irq in 0..ISA_IRQ_COUNT {
            let candidate = catalogue
                .j4_isa_source_candidate(irq)
                .ok_or(BridgeError::Capacity)?;
            if candidate.hardware_admission != HardwareAdmission::EvidenceRequired {
                return Err(BridgeError::HardwareEvidenceRequired);
            }
            sources[source_count] = Some(candidate);
            source_count += 1;
        }

        let plan = Self {
            catalogue,
            local_apic,
            ioapics,
            ioapic_count,
            sources,
            source_count,
        };
        plan.validate_freshness()?;
        Ok(plan)
    }

    pub const fn generation(&self) -> u32 {
        self.catalogue.generation()
    }

    pub const fn local_apic(&self) -> J4ControllerCandidate {
        self.local_apic
    }

    pub fn ioapics(&self) -> &[Option<J4ControllerCandidate>] {
        &self.ioapics[..self.ioapic_count]
    }

    pub fn sources(&self) -> &[Option<J4SourceCandidate>] {
        &self.sources[..self.source_count]
    }

    pub const fn ioapic_count(&self) -> usize {
        self.ioapic_count
    }

    pub const fn source_count(&self) -> usize {
        self.source_count
    }

    pub const fn hardware_programming_permitted(&self) -> bool {
        false
    }

    pub fn require_hardware_admission(&self) -> Result<(), BridgeError> {
        Err(BridgeError::HardwareEvidenceRequired)
    }

    pub fn validate_freshness(&self) -> Result<(), BridgeError> {
        self.catalogue
            .validate_ref(self.catalogue.local_apic().identity)
            .map_err(BridgeError::Firmware)?;
        for fact in self.catalogue.ioapics().iter().flatten() {
            self.catalogue
                .validate_ref(fact.identity)
                .map_err(BridgeError::Firmware)?;
        }
        for fact in self.catalogue.overrides().iter().flatten() {
            self.catalogue
                .validate_ref(fact.identity)
                .map_err(BridgeError::Firmware)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acpi::madt::{CpuEntry, IoApicEntry, LapicNmi, Madt, SourceOverride};

    fn empty_madt() -> Madt {
        Madt {
            lapic_address: 0xfee0_0000,
            flags: 1,
            lapic_address_overridden: false,
            cpus: [CpuEntry::EMPTY; super::super::j5::MAX_CPUS],
            cpu_count: 0,
            ioapics: [IoApicEntry::EMPTY; MAX_IOAPICS],
            ioapic_count: 0,
            overrides: [SourceOverride::EMPTY; super::super::j5::MAX_ISA_OVERRIDES],
            override_count: 0,
            nmis: [LapicNmi::EMPTY; super::super::j5::MAX_NMIS],
            nmi_count: 0,
            unsupported_entries: 0,
        }
    }

    #[test]
    fn normalized_firmware_becomes_candidate_only_j4_plan() {
        let catalogue = Catalogue::from_madt(&empty_madt(), 9).unwrap();
        let plan = J4FirmwarePlan::from_catalogue(&catalogue).unwrap();
        assert_eq!(plan.generation(), 9);
        assert_eq!(plan.ioapic_count(), 0);
        assert_eq!(plan.source_count(), ISA_IRQ_COUNT as usize);
        assert_eq!(plan.local_apic().verified_capabilities, None);
        assert_eq!(
            plan.local_apic().hardware_admission,
            HardwareAdmission::EvidenceRequired
        );
        assert!(!plan.hardware_programming_permitted());
        assert_eq!(
            plan.require_hardware_admission(),
            Err(BridgeError::HardwareEvidenceRequired)
        );
        assert!(plan.validate_freshness().is_ok());
    }

    #[test]
    fn stale_catalogue_reference_fails_closed() {
        let catalogue = Catalogue::from_madt(&empty_madt(), 9).unwrap();
        let plan = J4FirmwarePlan::from_catalogue(&catalogue).unwrap();
        assert!(plan.validate_freshness().is_ok());
        assert_eq!(
            catalogue.validate_ref(super::super::j5::FirmwareRef {
                generation: 8,
                identity: 0x1234,
            }),
            Err(J5Error::StaleReference)
        );
    }
}
