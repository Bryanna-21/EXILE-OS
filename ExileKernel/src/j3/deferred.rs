use super::{
    error::{J3Error, Result},
    identity::CompletionOwner,
    queue::{self, QueueEntry},
    types::DeliveryId,
};

/// Fixed-capacity deferred completion queue operations. No worker is created or scheduled.
pub(super) fn enqueue<const Q: usize>(
    queue: &mut [Option<QueueEntry>; Q],
    id: DeliveryId,
    owner: CompletionOwner,
    deadline: u64,
) -> Result<usize> {
    let slot = queue::free_slot(queue).ok_or(J3Error::QueueFull)?;
    queue[slot] = Some(QueueEntry {
        id,
        owner,
        deadline,
    });
    Ok(slot)
}

pub(super) fn remove<const Q: usize>(
    queue: &mut [Option<QueueEntry>; Q],
    slot: usize,
    id: DeliveryId,
    owner: CompletionOwner,
) -> Result<()> {
    let entry = queue
        .get(slot)
        .and_then(|v| *v)
        .ok_or(J3Error::QueueInvariant)?;
    if !queue::matches(entry, id, owner) {
        return Err(J3Error::QueueInvariant);
    }
    queue[slot] = None;
    Ok(())
}
