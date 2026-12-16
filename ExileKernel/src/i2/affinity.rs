use super::error::{I2Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Affinity {
    mask: u64,
}
impl Affinity {
    pub const fn single(cpu: u8) -> Result<Self> {
        if cpu >= 64 {
            Err(I2Error::InvalidAffinity)
        } else {
            Ok(Self { mask: 1u64 << cpu })
        }
    }
    pub const fn from_mask(mask: u64) -> Result<Self> {
        if mask == 0 {
            Err(I2Error::InvalidAffinity)
        } else {
            Ok(Self { mask })
        }
    }
    pub const fn mask(self) -> u64 {
        self.mask
    }
    pub const fn contains(self, cpu: u8) -> bool {
        cpu < 64 && self.mask & (1u64 << cpu) != 0
    }
}
