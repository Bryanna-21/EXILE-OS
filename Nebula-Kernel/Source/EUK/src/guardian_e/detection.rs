use super::event::ThreatKind;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counters {
    pub malformed: u32,
    pub denied: u32,
    pub rate_limited: u32,
    pub failed_connections: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}
pub const fn classify(c: Counters) -> Option<(ThreatKind, Severity)> {
    if c.malformed >= 16 {
        Some((ThreatKind::MalformedTraffic, Severity::Critical))
    } else if c.rate_limited >= 32 {
        Some((ThreatKind::RateAbuse, Severity::Warning))
    } else if c.failed_connections >= 24 {
        Some((ThreatKind::ConnectionAbuse, Severity::Warning))
    } else if c.denied >= 64 {
        Some((ThreatKind::PolicyViolation, Severity::Warning))
    } else {
        None
    }
}
