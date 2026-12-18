use super::{
    error::{Error, Result},
    limits::ResourceLimits,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResourceUsage {
    pub cpu_ticks: u64,
    pub memory_pages: u32,
    pub handles: u16,
    pub ipc_bytes: u32,
}
impl ResourceUsage {
    pub const fn within(self, l: ResourceLimits) -> bool {
        self.cpu_ticks <= l.cpu_ticks
            && self.memory_pages <= l.memory_pages
            && self.handles <= l.handles
            && self.ipc_bytes <= l.ipc_bytes
    }
    pub fn charge(&mut self, d: Self, l: ResourceLimits) -> Result<()> {
        let n = Self {
            cpu_ticks: self
                .cpu_ticks
                .checked_add(d.cpu_ticks)
                .ok_or(Error::LimitExceeded)?,
            memory_pages: self
                .memory_pages
                .checked_add(d.memory_pages)
                .ok_or(Error::LimitExceeded)?,
            handles: self
                .handles
                .checked_add(d.handles)
                .ok_or(Error::LimitExceeded)?,
            ipc_bytes: self
                .ipc_bytes
                .checked_add(d.ipc_bytes)
                .ok_or(Error::LimitExceeded)?,
        };
        if !n.within(l) {
            return Err(Error::LimitExceeded);
        }
        *self = n;
        Ok(())
    }
    pub fn release(&mut self, d: Self) -> Result<()> {
        if d.cpu_ticks != 0 || d.ipc_bytes != 0 {
            return Err(Error::InvalidRelease);
        }
        let n = Self {
            cpu_ticks: self.cpu_ticks,
            memory_pages: self
                .memory_pages
                .checked_sub(d.memory_pages)
                .ok_or(Error::AccountingUnderflow)?,
            handles: self
                .handles
                .checked_sub(d.handles)
                .ok_or(Error::AccountingUnderflow)?,
            ipc_bytes: self.ipc_bytes,
        };
        *self = n;
        Ok(())
    }
}
