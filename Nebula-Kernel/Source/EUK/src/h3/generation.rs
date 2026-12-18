use super::error::H3Error;

pub fn validate(current: u32, supplied: u32) -> Result<(), H3Error> {
    if current == supplied { Ok(()) } else { Err(H3Error::StaleGeneration) }
}
pub fn advance(current: u32) -> Result<u32, H3Error> {
    current.checked_add(1).ok_or(H3Error::StaleGeneration)
}
