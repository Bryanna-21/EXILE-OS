#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    Created,
    Runnable,
    Restricted,
    Terminating,
}
impl ProcessState {
    pub const fn may_execute(self) -> bool {
        matches!(self, Self::Runnable)
    }
    pub const fn may_communicate(self) -> bool {
        matches!(self, Self::Runnable | Self::Restricted)
    }
}
