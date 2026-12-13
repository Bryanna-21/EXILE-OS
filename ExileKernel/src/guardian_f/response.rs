use super::classification::ThreatClass;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseLevel {
    Observe,
    Restrict,
    Isolate,
    Lockdown,
    AdministratorReview,
}
pub const fn recommend(t: ThreatClass) -> ResponseLevel {
    match t {
        ThreatClass::Informational => ResponseLevel::Observe,
        ThreatClass::Suspicious => ResponseLevel::Restrict,
        ThreatClass::HighRisk => ResponseLevel::AdministratorReview,
        ThreatClass::Critical => ResponseLevel::Lockdown,
    }
}
