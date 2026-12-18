use super::{
    MAX_VECTORS_PER_REQUEST,
    error::{J1Error, Result},
    policy,
    request::{DeliveryMode, InterruptRequest},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptPlan {
    pub mode: DeliveryMode,
    pub vectors: u8,
}
pub fn validate(request: InterruptRequest) -> Result<InterruptPlan> {
    policy::authorize_plan()?;
    if !request.device.is_valid() {
        return Err(J1Error::InvalidDevice);
    }
    let count = usize::from(request.vectors);
    if count == 0 || count > MAX_VECTORS_PER_REQUEST {
        return Err(J1Error::InvalidVectorCount);
    }
    if request.mode == DeliveryMode::Msi && !count.is_power_of_two() {
        return Err(J1Error::InvalidMsiCount);
    }
    Ok(InterruptPlan {
        mode: request.mode,
        vectors: request.vectors,
    })
}
