use super::{
    delivery::DeliveryRecord,
    error::{J3Error, Result},
    types::DeliveryState,
};

pub(super) fn permitted(record: DeliveryRecord) -> Result<()> {
    match record.state {
        DeliveryState::Admitted if !record.dispatch_started => Ok(()),
        DeliveryState::Deferred if record.dispatch_started && record.outcome.is_some() => Ok(()),
        DeliveryState::RecoveryRequired
            if record.queue_slot.is_some()
                && record.dispatch_started
                && record.outcome.is_some() =>
        {
            Ok(())
        }
        DeliveryState::RecoveryRequired if !record.dispatch_started && record.outcome.is_none() => {
            Ok(())
        }
        _ => Err(J3Error::InvalidState),
    }
}
