#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkerState {
    #[default]
    Dormant,
    Ready,
    Running,
    Paused,
    Stopping,
    Stopped,
    Faulted,
}
