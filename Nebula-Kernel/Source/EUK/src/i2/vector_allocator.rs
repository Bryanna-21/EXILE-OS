use super::error::{I2Error, Result};
pub const FIRST: u8 = 0x30;
pub const LAST: u8 = 0xEF;
const COUNT: usize = (LAST - FIRST + 1) as usize;
pub struct VectorAllocator {
    used: [bool; COUNT],
    limit: usize,
}
impl VectorAllocator {
    pub const fn new() -> Self {
        Self {
            used: [false; COUNT],
            limit: COUNT,
        }
    }
    pub const fn with_capacity(requested: u16) -> Self {
        let limit = if requested as usize > COUNT {
            COUNT
        } else {
            requested as usize
        };
        Self {
            used: [false; COUNT],
            limit,
        }
    }
    pub fn allocate(&mut self) -> Result<u8> {
        for i in 0..self.limit {
            if !self.used[i] {
                self.used[i] = true;
                return Ok(FIRST + i as u8);
            }
        }
        Err(I2Error::VectorExhausted)
    }
    pub fn reserve(&mut self, v: u8) -> Result<()> {
        if v < FIRST || v > LAST || (v - FIRST) as usize >= self.limit {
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
        if v < FIRST || v > LAST || (v - FIRST) as usize >= self.limit {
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
        v >= FIRST
            && v <= LAST
            && ((v - FIRST) as usize) < self.limit
            && self.used[(v - FIRST) as usize]
    }
}
impl Default for VectorAllocator {
    fn default() -> Self {
        Self::new()
    }
}
