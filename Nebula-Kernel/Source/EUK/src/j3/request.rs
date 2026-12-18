use super::identity::CompletionOwner;

/// One explicit software-delivery request. `deadline` and `sequence` use caller ticks;
/// J3 does not read a clock or schedule itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryRequest {
    pub vector: u8,
    pub sequence: u64,
    pub deadline: u64,
    pub owner: CompletionOwner,
}
impl DeliveryRequest {
    pub const fn new(vector: u8, sequence: u64, deadline: u64, owner: CompletionOwner) -> Self {
        Self {
            vector,
            sequence,
            deadline,
            owner,
        }
    }
}
