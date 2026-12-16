use super::error::{I2Error, Result};
pub const FIRST: u8 = 0x30;
pub const LAST: u8 = 0xEF;
const COUNT: usize = (LAST - FIRST + 1) as usize;
pub struct VectorAllocator {
    used: [bool; COUNT],
}
impl VectorAllocator {
    pub const fn new() -> Self {
        Self {
            used: [false; COUNT],
        }
    }
    pub fn allocate(&mut self) -> Result<u8> {
        for i in 0..COUNT {
            if !self.used[i] {
                self.used[i] = true;
                return Ok(FIRST + i as u8);
            }
        }
        Err(I2Error::VectorExhausted)
    }
    pub fn reserve(&mut self, v: u8) -> Result<()> {
        if v < FIRST || v > LAST {
            return Err(I2Error::VectorUnavailable);
        }
        let x = &mut self.used[(v - FIRST) as usize];
        if *x {
            return Err(I2Error::VectorUnavailable);
        }
        *x = true;
        Ok(())
    }
    pub fn release(&mut self, v: u8) -> Result<()> {
        if v < FIRST || v > LAST {
            return Err(I2Error::VectorUnavailable);
        }
        let x = &mut self.used[(v - FIRST) as usize];
        if !*x {
            return Err(I2Error::VectorUnavailable);
        }
        *x = false;
        Ok(())
    }
    pub fn is_used(&self, v: u8) -> bool {
        v >= FIRST && v <= LAST && self.used[(v - FIRST) as usize]
    }
}
impl Default for VectorAllocator {
    fn default() -> Self {
        Self::new()
    }
}
