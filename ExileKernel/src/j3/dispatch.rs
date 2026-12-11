use super::{
    error::{J3Error, Result},
    types::{DeliveryState, DispatchOutcome},
};

pub(super) fn begin(state: DeliveryState) -> Result<DeliveryState> {
    if state != DeliveryState::Admitted {
        return Err(J3Error::InvalidState);
    }
    Ok(DeliveryState::Dispatching)
}
pub(super) fn finish(outcome: DispatchOutcome) -> (DeliveryState, DispatchOutcome) {
    (DeliveryState::AwaitingAcknowledgement, outcome)
}
