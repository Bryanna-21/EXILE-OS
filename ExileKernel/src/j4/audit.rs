use crate::j4::{errors::J4Error, route::RouteState};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuditReport {
    pub controllers: usize,
    pub sources: usize,
    pub routes: usize,
    pub reserved_routes: usize,
    pub recovery_routes: usize,
    pub transactions: usize,
    pub errors: u32,
}
impl AuditReport {
    pub const fn is_clean(&self) -> bool {
        self.errors == 0
    }
}
pub fn mark(report: &mut AuditReport, ok: bool) {
    if !ok {
        report.errors = report.errors.saturating_add(1)
    }
}
pub fn route_is_published(state: RouteState) -> bool {
    state == RouteState::Active
}
pub const fn corruption_error() -> J4Error {
    J4Error::AuditFailed
}
