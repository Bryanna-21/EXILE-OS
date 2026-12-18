//! Checked ownership counter operations shared by lifecycle paths.
use super::error::H2Error;

pub fn retain(value: u32) -> Result<u32, H2Error> {
    value.checked_add(1).ok_or(H2Error::ReferenceOverflow)
}
pub fn drop_reference(value: u32) -> Result<u32, H2Error> {
    value.checked_sub(1).ok_or(H2Error::ReferenceUnderflow)
}
pub fn add_pin(value: u32) -> Result<u32, H2Error> {
    value.checked_add(1).ok_or(H2Error::PinOverflow)
}
pub fn drop_pin(value: u32) -> Result<u32, H2Error> {
    value.checked_sub(1).ok_or(H2Error::PinUnderflow)
}
