#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    Boot,
    Kernel,
    Memory,
    Device,
    Process,
    Service,
    Ipc,
    Network,
    ControlPlane,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Denied,
    Authorized,
    Malformed,
    LimitExceeded,
    StateChanged,
    PolicyChanged,
    ComponentFailure,
    Anomaly,
    Lockdown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityEvent {
    pub subsystem: Subsystem,
    pub kind: EventKind,
    pub severity: u8,
    pub subject: u64,
    pub object: u64,
    pub tick: u64,
}
