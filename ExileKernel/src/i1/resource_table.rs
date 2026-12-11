//! Per-device reservation counters. Enforces the per-device quota and lets the audit
//! cross-check the registry's own bookkeeping.
use crate::e2::device_id::DeviceId;

use super::error::{I1Error, Result};
use super::types::MAX_RESERVATIONS_PER_DEVICE;

pub struct OwnerIndex<const D: usize> {
    entries: [Option<(DeviceId, u16)>; D],
}

impl<const D: usize> OwnerIndex<D> {
    pub const fn new() -> Self {
        Self { entries: [None; D] }
    }
    pub fn count(&self, device: DeviceId) -> u16 {
        self.entries
            .iter()
            .flatten()
            .find(|(d, _)| *d == device)
            .map_or(0, |(_, n)| *n)
    }
    pub fn total(&self) -> u32 {
        self.entries
            .iter()
            .flatten()
            .map(|(_, n)| u32::from(*n))
            .sum()
    }
    pub fn devices(&self) -> usize {
        self.entries.iter().flatten().count()
    }
    pub fn increment(&mut self, device: DeviceId) -> Result<()> {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .flatten()
            .find(|(d, _)| *d == device)
        {
            if entry.1 >= MAX_RESERVATIONS_PER_DEVICE {
                return Err(I1Error::QuotaExceeded);
            }
            entry.1 += 1;
            return Ok(());
        }
        let slot = self
            .entries
            .iter_mut()
            .find(|e| e.is_none())
            .ok_or(I1Error::TableFull)?;
        *slot = Some((device, 1));
        Ok(())
    }
    pub fn decrement(&mut self, device: DeviceId) -> Result<()> {
        let pos = self
            .entries
            .iter()
            .position(|e| e.is_some_and(|(d, _)| d == device))
            .ok_or(I1Error::InvalidState)?;
        if let Some((_, n)) = self.entries[pos].as_mut() {
            *n -= 1;
            if *n == 0 {
                self.entries[pos] = None;
            }
        }
        Ok(())
    }
    pub fn iter(&self) -> impl Iterator<Item = (DeviceId, u16)> + '_ {
        self.entries.iter().flatten().copied()
    }
}

impl<const D: usize> Default for OwnerIndex<D> {
    fn default() -> Self {
        Self::new()
    }
}
