use super::{record::AllocationId, state::LifecycleState};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diagnostic {
    pub id: AllocationId, pub state: LifecycleState, pub pages: u64,
    pub attempts: u8, pub has_error: bool,
}
pub fn snapshot(id: AllocationId, state: LifecycleState, pages: u64, attempts: u8, has_error: bool) -> Diagnostic {
    Diagnostic { id, state, pages, attempts, has_error }
}
