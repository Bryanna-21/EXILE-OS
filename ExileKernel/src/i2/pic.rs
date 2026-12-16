//! Policy-only legacy PIC metadata. Hardware operations remain in the existing pic backend.
use super::error::{I2Error, Result};
pub const IRQ_COUNT: u8 = 16;
pub const CASCADE: u8 = 2;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PicLine {
    pub irq: u8,
    pub masked: bool,
}
pub fn validate_irq(irq: u8) -> Result<()> {
    if irq >= IRQ_COUNT || irq == CASCADE {
        Err(I2Error::InvalidSource)
    } else {
        Ok(())
    }
}
