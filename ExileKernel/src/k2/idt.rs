use crate::k2::error::K2Error;

pub struct IdtCoverage {
    bits: [u64; 4],
}

impl IdtCoverage {
    pub const fn new() -> Self {
        Self { bits: [0; 4] }
    }

    pub fn set(&mut self, vector: u8) {
        let index = vector as usize;
        self.bits[index / 64] |= 1u64 << (index % 64);
    }

    pub fn contains(&self, vector: u8) -> bool {
        let index = vector as usize;
        self.bits[index / 64] & (1u64 << (index % 64)) != 0
    }

    pub fn require_core_exceptions(&self) -> Result<(), K2Error> {
        for vector in [0u8, 1, 2, 3, 6, 8, 10, 11, 12, 13, 14, 16, 17, 18, 20, 21, 28, 29, 30] {
            if !self.contains(vector) {
                return Err(K2Error::NotFound);
            }
        }
        Ok(())
    }
}
