use super::error::{I2Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Affinity {
    mask: u64,
}
impl Affinity {
    pub const fn single(cpu: u32) -> Result<Self> {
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
    pub fn all(map: &super::destination::CpuMap) -> Self {
        Self {
            mask: map.present_mask(),
        }
    }
    pub fn validate(self, map: &super::destination::CpuMap) -> Result<()> {
        let present = map.present_mask();
        if self.mask == 0 || self.mask & !present != 0 {
            return Err(I2Error::InvalidAffinity);
        }
        if self.mask & map.online_mask() == 0 {
            Err(I2Error::NoCpuAvailable)
        } else {
            Ok(())
        }
    }
    pub const fn contains(self, cpu: u32) -> bool {
        cpu < 64 && self.mask & (1u64 << cpu) != 0
    }
}
