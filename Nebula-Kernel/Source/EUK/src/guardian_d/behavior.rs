#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BehaviorCounters {
    pub denied_ops: u32,
    pub denied_ipc: u32,
    pub denied_exec: u32,
    pub service_changes: u32,
}
impl BehaviorCounters {
    pub fn record_denial(&mut self) {
        self.denied_ops = self.denied_ops.saturating_add(1)
    }
    pub fn record_ipc_denial(&mut self) {
        self.denied_ipc = self.denied_ipc.saturating_add(1);
        self.record_denial()
    }
    pub fn record_exec_denial(&mut self) {
        self.denied_exec = self.denied_exec.saturating_add(1);
        self.record_denial()
    }
    pub fn record_service_change(&mut self) {
        self.service_changes = self.service_changes.saturating_add(1)
    }
}
