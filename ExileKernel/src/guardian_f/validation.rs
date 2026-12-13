use super::evidence::{EvidenceClass, EvidenceRecord};
pub const REQUIRED: [EvidenceClass; 3] = [
    EvidenceClass::StaticAudit,
    EvidenceClass::HostUnit,
    EvidenceClass::Integration,
];
pub fn missing(records: &[EvidenceRecord]) -> usize {
    REQUIRED
        .iter()
        .filter(|c| !records.iter().any(|r| r.class == **c && r.passed))
        .count()
}
pub const fn hardware_claim_supported(records: &[EvidenceRecord]) -> bool {
    let mut i = 0;
    while i < records.len() {
        if matches!(records[i].class, EvidenceClass::PhysicalHardware) && records[i].passed {
            return true;
        }
        i += 1
    }
    false
}
