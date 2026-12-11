
use super::{identity::CompletionOwner, types::DeliveryId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QueueEntry {
    pub(super) id: DeliveryId,
    pub(super) owner: CompletionOwner,
    pub(super) deadline: u64,
}
pub(super) fn free_slot<const Q: usize>(queue: &[Option<QueueEntry>; Q]) -> Option<usize> {
    queue.iter().position(Option::is_none)
}
pub(super) fn matches(entry: QueueEntry, id: DeliveryId, owner: CompletionOwner) -> bool {
    entry.id == id && entry.owner == owner
}
