//! Local APIC facts; no MSR or MMIO access is performed by I2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalApicInfo {
    pub apic_id: u32,
    pub x2apic: bool,
    pub enabled: bool,
}
