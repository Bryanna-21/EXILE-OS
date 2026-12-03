//! Host-only configuration-space mock; production code has no mutable config abstraction.
use super::{bdf::Bdf, config::ConfigRead, Error, Result};

pub struct MockConfig {
    words: [[[u32; 64]; 8]; 32],
    pub fail: bool,
}

impl MockConfig {
    pub const fn new() -> Self {
        Self { words: [[[0; 64]; 8]; 32], fail: false }
    }

    pub fn set32(&mut self, bdf: Bdf, offset: u16, value: u32) {
        if bdf.segment == 0
            && bdf.bus == 0
            && bdf.device < 32
            && bdf.function < 8
            && offset < 256
            && offset & 3 == 0
        {
            self.words[bdf.device as usize][bdf.function as usize][(offset / 4) as usize] = value;
        }
    }
}

impl ConfigRead for MockConfig {
    fn read32(&mut self, bdf: Bdf, offset: u16) -> Result<u32> {
        if self.fail
            || bdf.segment != 0
            || bdf.bus != 0
            || bdf.device >= 32
            || bdf.function >= 8
            || offset >= 256
            || offset & 3 != 0
        {
            return Err(Error::ConfigRead);
        }
        Ok(self.words[bdf.device as usize][bdf.function as usize][(offset / 4) as usize])
    }
}
