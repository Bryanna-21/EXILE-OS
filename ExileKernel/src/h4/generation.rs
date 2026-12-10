use super::error::H4Error;

pub fn validate(expected: u32, actual: u32) -> Result<(), H4Error> {
    if expected == actual {
        Ok(())
    } else {
        Err(H4Error::StaleGeneration)
    }
}
pub fn advance(current: u32) -> Result<u32, H4Error> {
    current.checked_add(1).ok_or(H4Error::StaleGeneration)
}
