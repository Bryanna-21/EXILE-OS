use super::error::{I2Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Generation(u32);
impl Generation {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }
    pub const fn initial() -> Self {
        Self(1)
    }
    pub const fn get(self) -> u32 {
        self.0
    }
    pub fn next(self) -> Result<Self> {
        self.0
            .checked_add(1)
            .filter(|v| *v != 0)
            .map(Self)
            .ok_or(I2Error::GenerationExhausted)
    }
}
