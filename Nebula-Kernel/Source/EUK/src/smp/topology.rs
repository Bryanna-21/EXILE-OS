//! SMP topology: validated CPU list built from the ACPI MADT (Mission C5).
//! SPDX-License-Identifier: Apache-2.0
//!
//! Pure logic, no hardware access. Input is the parsed MADT CPU entries (xAPIC "Processor Local
//! APIC" and x2APIC entries, already decoded by `acpi::madt`), the local APIC base the firmware
//! advertised, the APIC id of the CPU we are running on, and the chosen APIC mode.
//!
//! Output is a list with the BSP at logical index 0 and the other enabled CPUs after it in
//! firmware order. Anything the kernel cannot run safely is an error rather than being silently
//! ignored:
//! * the BSP is not in the table, or is marked disabled
//! * two enabled entries share an APIC id (IPIs would reach the wrong CPU)
//! * xAPIC mode but a CPU's APIC id is 0xFF or larger (not addressable; needs x2APIC)
//! * unusable APIC base address
//! CPUs beyond the processor limit are dropped and counted, never started.
//! Disabled entries are skipped (hot-add is not supported, even for `online_capable` ones).
use super::MAX_CPUS;
use crate::acpi::madt::CpuEntry;
use crate::apic::Mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuDesc {
    pub apic_id: u32,
    pub acpi_id: u32,
    /// Came from a Processor Local x2APIC structure.
    pub x2apic_entry: bool,
}

impl CpuDesc {
    const EMPTY: Self = Self { apic_id: 0, acpi_id: 0, x2apic_entry: false };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopologyError {
    NoCpus,
    BspMissing,
    BspDisabled,
    DuplicateApicId(u32),
    /// APIC id cannot be addressed in xAPIC mode (>= 0xFF).
    NeedsX2apic(u32),
    BadLapicAddress,
    BadLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Topology {
    cpus: [CpuDesc; MAX_CPUS],
    count: usize,
    pub lapic_base: u64,
    /// Enabled CPUs beyond the processor limit that will not be started.
    pub dropped: u32,
    /// Disabled / hot-add-only entries that were skipped.
    pub skipped: u32,
    pub mode: Mode,
}

pub const XAPIC_MAX_ID: u32 = 0xFE;

impl Topology {
    pub fn cpus(&self) -> &[CpuDesc] {
        &self.cpus[..self.count]
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn bsp(&self) -> &CpuDesc {
        &self.cpus[0]
    }
    /// Logical index of the CPU with this APIC id.
    pub fn index_of(&self, apic_id: u32) -> Option<usize> {
        self.cpus().iter().position(|c| c.apic_id == apic_id)
    }

    /// `limit` is the number of CPUs to manage (1..=MAX_CPUS).
    pub fn build(
        entries: &[CpuEntry],
        lapic_address: u64,
        bsp_apic_id: u32,
        mode: Mode,
        limit: usize,
    ) -> Result<Self, TopologyError> {
        if limit == 0 || limit > MAX_CPUS {
            return Err(TopologyError::BadLimit);
        }
        if lapic_address == 0 || lapic_address % 4096 != 0 || lapic_address > u32::MAX as u64 {
            return Err(TopologyError::BadLapicAddress);
        }
        let mut skipped = 0u32;
        let mut enabled = [CpuDesc::EMPTY; crate::acpi::madt::MAX_CPUS];
        let mut n = 0usize;
        let mut bsp_seen = false;
        for e in entries {
            if !e.enabled {
                // The BSP being disabled is a firmware bug we must report.
                if e.apic_id == bsp_apic_id {
                    return Err(TopologyError::BspDisabled);
                }
                skipped += 1;
                continue;
            }
            if mode == Mode::XApic && e.apic_id > XAPIC_MAX_ID {
                return Err(TopologyError::NeedsX2apic(e.apic_id));
            }
            if enabled[..n].iter().any(|c| c.apic_id == e.apic_id) {
                return Err(TopologyError::DuplicateApicId(e.apic_id));
            }
            if n == enabled.len() {
                // More than the MADT parser holds; the parser already caps, so treat as limit.
                continue;
            }
            if e.apic_id == bsp_apic_id {
                bsp_seen = true;
            }
            enabled[n] = CpuDesc { apic_id: e.apic_id, acpi_id: e.acpi_id, x2apic_entry: e.x2apic };
            n += 1;
        }
        if n == 0 {
            return Err(TopologyError::NoCpus);
        }
        if !bsp_seen {
            return Err(TopologyError::BspMissing);
        }
        let mut cpus = [CpuDesc::EMPTY; MAX_CPUS];
        let mut count = 0;
        let bsp = enabled[..n]
            .iter()
            .find(|c| c.apic_id == bsp_apic_id)
            .copied()
            .ok_or(TopologyError::BspMissing)?;
        cpus[0] = bsp;
        count += 1;
        let mut dropped = 0u32;
        for c in enabled[..n].iter().filter(|c| c.apic_id != bsp_apic_id) {
            if count < limit {
                cpus[count] = *c;
                count += 1;
            } else {
                dropped += 1;
            }
        }
        Ok(Self { cpus, count, lapic_base: lapic_address, dropped, skipped, mode })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u32, enabled: bool) -> CpuEntry {
        CpuEntry { acpi_id: id, apic_id: id, enabled, online_capable: false, x2apic: false }
    }

    const BASE: u64 = 0xFEE0_0000;

    #[test]
    fn bsp_is_always_index_zero() {
        let t = Topology::build(&[e(0, true), e(1, true), e(2, true)], BASE, 2, Mode::XApic, 4).unwrap();
        assert_eq!(t.bsp().apic_id, 2);
        let ids: Vec<u32> = t.cpus().iter().map(|c| c.apic_id).collect();
        assert_eq!(ids, vec![2, 0, 1]);
        assert_eq!(t.index_of(1), Some(2));
        assert_eq!(t.index_of(9), None);
    }

    #[test]
    fn two_and_four_cpu_configs() {
        let two = Topology::build(&[e(0, true), e(1, true)], BASE, 0, Mode::XApic, 8).unwrap();
        assert_eq!(two.count(), 2);
        let four: Vec<_> = (0..4).map(|i| e(i, true)).collect();
        assert_eq!(Topology::build(&four, BASE, 0, Mode::XApic, 8).unwrap().count(), 4);
    }

    #[test]
    fn processor_limit_drops_and_counts() {
        let v: Vec<_> = (0..6).map(|i| e(i, true)).collect();
        let t = Topology::build(&v, BASE, 0, Mode::XApic, 4).unwrap();
        assert_eq!((t.count(), t.dropped), (4, 2));
        // BSP beyond the limit in firmware order is still kept at index 0.
        let t = Topology::build(&v, BASE, 5, Mode::XApic, 2).unwrap();
        assert_eq!(t.bsp().apic_id, 5);
        assert_eq!(t.count(), 2);
        assert_eq!(Topology::build(&v, BASE, 0, Mode::XApic, 0), Err(TopologyError::BadLimit));
        assert_eq!(
            Topology::build(&v, BASE, 0, Mode::XApic, MAX_CPUS + 1),
            Err(TopologyError::BadLimit)
        );
    }

    #[test]
    fn duplicates_and_missing_bsp_are_errors() {
        assert_eq!(
            Topology::build(&[e(0, true), e(1, true), e(1, true)], BASE, 0, Mode::XApic, 4),
            Err(TopologyError::DuplicateApicId(1))
        );
        assert_eq!(
            Topology::build(&[e(0, true), e(1, true)], BASE, 7, Mode::XApic, 4),
            Err(TopologyError::BspMissing)
        );
        assert_eq!(
            Topology::build(&[e(0, false), e(1, true)], BASE, 0, Mode::XApic, 4),
            Err(TopologyError::BspDisabled)
        );
        assert_eq!(Topology::build(&[], BASE, 0, Mode::XApic, 4), Err(TopologyError::NoCpus));
        assert_eq!(
            Topology::build(&[e(0, false)], BASE, 3, Mode::XApic, 4),
            Err(TopologyError::NoCpus)
        );
    }

    #[test]
    fn disabled_entries_are_skipped_even_if_online_capable() {
        let mut hot = e(2, false);
        hot.online_capable = true;
        let t = Topology::build(&[e(0, true), e(1, true), hot], BASE, 0, Mode::XApic, 4).unwrap();
        assert_eq!((t.count(), t.skipped), (2, 1));
    }

    #[test]
    fn xapic_cannot_address_large_ids() {
        let mut big = e(300, true);
        big.x2apic = true;
        assert_eq!(
            Topology::build(&[e(0, true), big], BASE, 0, Mode::XApic, 4),
            Err(TopologyError::NeedsX2apic(300))
        );
        assert_eq!(
            Topology::build(&[e(0, true), e(0xFF, true)], BASE, 0, Mode::XApic, 4),
            Err(TopologyError::NeedsX2apic(0xFF)),
            "0xFF is the xAPIC broadcast id"
        );
        let t = Topology::build(&[e(0, true), big], BASE, 0, Mode::X2Apic, 4).unwrap();
        assert!(t.cpus()[1].x2apic_entry);
    }

    #[test]
    fn lapic_address_validation() {
        for bad in [0u64, 0xFEE0_0010, 0x1_FEE0_0000] {
            assert_eq!(
                Topology::build(&[e(0, true)], bad, 0, Mode::XApic, 1),
                Err(TopologyError::BadLapicAddress)
            );
        }
    }
}
