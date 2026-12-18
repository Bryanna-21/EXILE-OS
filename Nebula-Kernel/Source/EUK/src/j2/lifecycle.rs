#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingState {
    Binding,
    Bound,
    UnregistrationPending,
    RecoveryRequired,
}
impl BindingState {
    pub const fn is_recoverable(self) -> bool {
        matches!(self, Self::UnregistrationPending | Self::RecoveryRequired)
    }
}
