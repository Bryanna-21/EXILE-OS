
use crate::irq;
use super::{error::{J3Error, Result}, request::DeliveryRequest};

pub fn validate_request(request: DeliveryRequest, now: u64) -> Result<()> {
    if !irq::is_registrable(request.vector) || !irq::is_external_vector(request.vector) {
        return Err(J3Error::InvalidVector);
    }
    if request.sequence == 0 { return Err(J3Error::InvalidSequence); }
    if request.deadline <= now { return Err(J3Error::InvalidDeadline); }
    Ok(())
}
