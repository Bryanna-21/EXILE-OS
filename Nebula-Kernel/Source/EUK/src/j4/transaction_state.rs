#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionState {
    Prepared,
    Validated,
    Reserved,
    Committed,
    Aborted,
    RecoveryRequired,
}
