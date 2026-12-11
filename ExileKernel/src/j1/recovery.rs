use super::generation::InterruptId;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecoveryReport {
    pub attempted: usize,
    pub recovered: usize,
    pub remaining: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryObligation {
    pub id: InterruptId,
    pub remaining_vectors: usize,
}
