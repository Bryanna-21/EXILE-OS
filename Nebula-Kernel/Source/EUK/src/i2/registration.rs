use super::{
    error::{I2Error, Result},
    handler::Handler,
    route::RouteHandle,
};
use crate::irq::Owner;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandlerToken {
    pub(crate) route: RouteHandle,
    pub(crate) owner: Owner,
    pub(crate) vector: u8,
}
impl HandlerToken {
    pub const fn vector(&self) -> u8 {
        self.vector
    }
}
pub(crate) fn owner_for(slot: u16, generation: u32) -> Result<Owner> {
    Owner::new(
        0x2000_0000u32
            .wrapping_add((slot as u32) << 12)
            .wrapping_add(generation & 0xfff),
    )
    .ok_or(I2Error::GenerationExhausted)
}
pub(crate) fn _handler_type(_: Handler) {}
