use super::{priority::Priority, record::AllocationId};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub id: AllocationId,
    pub pages: u64,
    pub priority: Priority,
    pub cost: u32,
    pub reclaimable: bool,
}
