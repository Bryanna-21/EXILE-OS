use super::{
    delivery::DeliveryRecord,
    error::{J3Error, Result},
    identity::CompletionOwner,
    types::DeliveryState,
};

pub(super) fn validate(record: DeliveryRecord, owner: CompletionOwner, now: u64) -> Result<()> {
    if record.owner != owner {
        return Err(J3Error::WrongOwner);
    }
    if record.state != DeliveryState::AwaitingAcknowledgement {
        return Err(J3Error::InvalidState);
    }
    if now >= record.deadline {
        return Err(J3Error::Expired);
    }
    Ok(())
}
