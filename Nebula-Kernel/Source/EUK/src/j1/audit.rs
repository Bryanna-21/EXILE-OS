use super::{lifecycle::ReservationState, registry::InterruptRegistry};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditFinding {
    InvalidDevice,
    SlotGenerationMismatch,
    ActiveCountMismatch,
    VectorNotOwned,
    DuplicateVector,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuditReport {
    pub records: usize,
    pub active: usize,
    pub pending: usize,
    pub findings: usize,
    pub truncated: bool,
}
impl AuditReport {
    pub const fn is_clean(self) -> bool {
        self.findings == 0
    }
}

pub fn audit<const N: usize, const V: usize>(registry: &InterruptRegistry<N, V>) -> AuditReport {
    let mut report = AuditReport::default();
    for (index, slot) in registry.slots.iter().enumerate() {
        let Some(record) = slot.record else { continue };
        report.records += 1;
        if !record.device.is_valid() {
            report.findings += 1;
        }
        if usize::from(record.id.slot()) != index
            || !slot.generation.matches(record.id.generation())
        {
            report.findings += 1;
        }
        match record.state {
            ReservationState::Active => {
                report.active += 1;
                if record.vectors.len() != usize::from(record.requested) {
                    report.findings += 1;
                }
            }
            _ => {
                report.pending += 1;
                report.findings += 1;
            }
        }
        for lease in record.vectors.iter() {
            if !registry.pool.owns(lease) {
                report.findings += 1;
            }
            for other in registry.slots.iter().filter_map(|s| s.record) {
                if other.id != record.id && other.vectors.iter().any(|v| v.vector == lease.vector) {
                    report.findings += 1;
                    break;
                }
            }
        }
    }
    report.truncated = report.findings > 16;
    report
}
