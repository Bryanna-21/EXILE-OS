use super::event::{SecurityEvent, Subsystem};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnforcementPoint {
    KernelOperation,
    DeviceAccess,
    ProcessOperation,
    ServiceOperation,
    IpcTransfer,
    NetworkIngress,
    NetworkEgress,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityRequest {
    pub point: EnforcementPoint,
    pub subsystem: Subsystem,
    pub subject: u64,
    pub object: u64,
    pub operation: u16,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateDecision {
    Allow,
    Deny,
    AuditOnly,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntegrationReceipt {
    pub request: SecurityRequest,
    pub decision: GateDecision,
    pub policy_version: u64,
}
impl IntegrationReceipt {
    pub const fn event(self, tick: u64) -> SecurityEvent {
        SecurityEvent {
            subsystem: self.request.subsystem,
            kind: if matches!(self.decision, GateDecision::Deny) {
                super::event::EventKind::Denied
            } else {
                super::event::EventKind::StateChanged
            },
            severity: if matches!(self.decision, GateDecision::Deny) {
                2
            } else {
                0
            },
            subject: self.request.subject,
            object: self.request.object,
            tick,
        }
    }
}
