#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationState {
    Allocating,
    Active,
    ReleasePending,
    RecoveryPending,
}
impl ReservationState {
    pub const fn is_pending(self) -> bool {
        matches!(
            self,
            Self::Allocating | Self::ReleasePending | Self::RecoveryPending
        )
    }
}
