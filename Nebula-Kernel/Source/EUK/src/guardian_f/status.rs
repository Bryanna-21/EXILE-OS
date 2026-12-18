#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityState {
    Uninitialized,
    Active,
    Restricted,
    Degraded,
    Lockdown,
    Recovery,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub state: SecurityState,
    pub policy_version: u64,
    pub event_drops: u64,
    pub last_transition: u64,
    pub enabled_subsystems: u16,
}
impl Status {
    pub const fn new() -> Self {
        Self {
            state: SecurityState::Uninitialized,
            policy_version: 0,
            event_drops: 0,
            last_transition: 0,
            enabled_subsystems: 0,
        }
    }
}
