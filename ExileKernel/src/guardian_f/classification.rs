use super::event::{EventKind, SecurityEvent};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreatClass {
    Informational,
    Suspicious,
    HighRisk,
    Critical,
}
pub const fn classify(e: SecurityEvent, repeats: u32) -> ThreatClass {
    if e.severity >= 4 || e.kind == EventKind::ComponentFailure && e.severity >= 3 {
        ThreatClass::Critical
    } else if repeats >= 32 || e.severity >= 3 {
        ThreatClass::HighRisk
    } else if repeats >= 8
        || matches!(
            e.kind,
            EventKind::Denied | EventKind::Malformed | EventKind::Anomaly
        )
    {
        ThreatClass::Suspicious
    } else {
        ThreatClass::Informational
    }
}
