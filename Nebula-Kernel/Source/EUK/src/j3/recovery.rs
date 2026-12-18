use super::{
    delivery::DeliveryRecord,
    error::{J3Error, Result},
    queue::{self, QueueEntry},
    types::DeliveryState,
};

pub(super) fn recover_deferred<const Q: usize>(
    record: &mut DeliveryRecord,
    queue: &[Option<QueueEntry>; Q],
    now: u64,
    new_deadline: u64,
) -> Result<()> {
    if record.state != DeliveryState::RecoveryRequired {
        return Err(J3Error::InvalidState);
    }
    let slot = record.queue_slot.ok_or(J3Error::RecoveryRequired)? as usize;
    let entry = queue
        .get(slot)
        .and_then(|v| *v)
        .ok_or(J3Error::QueueInvariant)?;
    if !queue::matches(entry, record.id(), record.owner) || entry.deadline != record.deadline {
        return Err(J3Error::QueueInvariant);
    }
    validate_deadline(now, new_deadline)?;
    record.deadline = new_deadline;
    record.state = DeliveryState::Deferred;
    Ok(())
}

pub(super) fn validate_deadline(now: u64, deadline: u64) -> Result<()> {
    if deadline <= now {
        return Err(J3Error::InvalidDeadline);
    }
    Ok(())
}
