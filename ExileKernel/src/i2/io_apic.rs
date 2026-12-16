//! I/O APIC routing facts and redirection-entry validation.
use super::error::{I2Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoApicInfo {
    pub id: u8,
    pub physical_address: u64,
    pub gsi_base: u32,
    pub redirection_entries: u16,
}
impl IoApicInfo {
    pub fn contains(&self, gsi: u32) -> bool {
        gsi >= self.gsi_base && (gsi - self.gsi_base) < self.redirection_entries as u32
    }
    pub fn validate(&self) -> Result<()> {
        if self.physical_address == 0
            || self.physical_address & 0xfff != 0
            || self.redirection_entries == 0
        {
            Err(I2Error::InvalidDescriptor)
        } else {
            Ok(())
        }
    }
}
