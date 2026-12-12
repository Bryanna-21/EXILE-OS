use super::{ids::Generation, lifecycle::Phase, mode::SecurityMode};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityState {
    pub phase: Phase,
    pub mode: SecurityMode,
    pub generation: Generation,
    pub audit_fault: bool,
}
