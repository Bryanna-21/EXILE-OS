use super::{
    accounting::ResourceUsage,
    capability::CapabilitySet,
    error::{Error, Result},
    identity::ProcessIdentity,
    limits::ResourceLimits,
    state::ProcessState,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessRecord {
    pub identity: ProcessIdentity,
    pub capabilities: CapabilitySet,
    pub limits: ResourceLimits,
    pub usage: ResourceUsage,
    pub state: ProcessState,
}
impl ProcessRecord {
    pub const fn new(
        identity: ProcessIdentity,
        capabilities: CapabilitySet,
        limits: ResourceLimits,
    ) -> Self {
        Self {
            identity,
            capabilities,
            limits,
            usage: ResourceUsage {
                cpu_ticks: 0,
                memory_pages: 0,
                handles: 0,
                ipc_bytes: 0,
            },
            state: ProcessState::Created,
        }
    }
    pub fn transition(&mut self, n: ProcessState) -> Result<()> {
        let ok = matches!(
            (self.state, n),
            (
                ProcessState::Created,
                ProcessState::Runnable | ProcessState::Restricted
            ) | (
                ProcessState::Runnable,
                ProcessState::Restricted | ProcessState::Terminating
            ) | (
                ProcessState::Restricted,
                ProcessState::Runnable | ProcessState::Terminating
            )
        );
        if !ok {
            return Err(Error::ProcessNotRunnable);
        }
        self.state = n;
        Ok(())
    }
    pub fn charge(&mut self, d: ResourceUsage) -> Result<()> {
        self.usage.charge(d, self.limits)
    }
    pub fn release(&mut self, d: ResourceUsage) -> Result<()> {
        self.usage.release(d)
    }
}
