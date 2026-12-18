#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceClass {
    StaticAudit,
    HostUnit,
    Qemu,
    PhysicalHardware,
    Integration,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvidenceRecord {
    pub class: EvidenceClass,
    pub suite: u16,
    pub passed: bool,
    pub count: u32,
    pub commit: [u8; 20],
}
