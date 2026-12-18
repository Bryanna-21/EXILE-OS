use super::error::{I2Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct InterruptVector(u8);
impl InterruptVector {
    pub const fn new(v: u8) -> Result<Self> {
        if v >= 0x30 && v <= 0xef {
            Ok(Self(v))
        } else {
            Err(I2Error::VectorUnavailable)
        }
    }
    pub const fn raw(self) -> u8 {
        self.0
    }
}
