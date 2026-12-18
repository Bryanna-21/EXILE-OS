//! Bounded table of devices whose sized BARs have been described to I1.
//! Registration records metadata only; it reserves nothing and touches no hardware.
use crate::e2::device_id::DeviceId;

use super::bar::BarSet;
use super::error::{I1Error, Result};

#[derive(Debug, Clone, Copy)]
struct Entry {
    id: DeviceId,
    bars: BarSet,
}

pub struct DeviceTable<const D: usize> {
    entries: [Option<Entry>; D],
}

impl<const D: usize> DeviceTable<D> {
    pub const fn new() -> Self {
        Self { entries: [None; D] }
    }
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn register(&mut self, id: DeviceId, bars: BarSet) -> Result<()> {
        if !id.is_valid() {
            return Err(I1Error::InvalidDevice);
        }
        if self.entries.iter().flatten().any(|e| e.id == id) {
            return Err(I1Error::DeviceExists);
        }
        let slot = self
            .entries
            .iter_mut()
            .find(|e| e.is_none())
            .ok_or(I1Error::TableFull)?;
        *slot = Some(Entry { id, bars });
        Ok(())
    }
    pub fn bars(&self, id: DeviceId) -> Option<&BarSet> {
        self.entries
            .iter()
            .flatten()
            .find(|e| e.id == id)
            .map(|e| &e.bars)
    }
    /// `active_reservations` is the registry's count for this device; a device with live
    /// reservations (including pending releases) cannot be forgotten.
    pub fn unregister(&mut self, id: DeviceId, active_reservations: u16) -> Result<()> {
        if active_reservations != 0 {
            return Err(I1Error::DeviceInUse);
        }
        let slot = self
            .entries
            .iter_mut()
            .find(|e| e.is_some_and(|e| e.id == id))
            .ok_or(I1Error::DeviceUnknown)?;
        *slot = None;
        Ok(())
    }
}

impl<const D: usize> Default for DeviceTable<D> {
    fn default() -> Self {
        Self::new()
    }
}
