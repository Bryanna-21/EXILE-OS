//! BAR descriptors and per-function BAR sets built from G2's pure decoder output.
use crate::e2::device_id::DeviceId;
use crate::g2::bar::{BarResource, validate_sized_resource};

use super::address_range::CheckedRange;
use super::error::{I1Error, Result};
use super::resource::ResourceDescriptor;
use super::resource_kind::ResourceKind;
use super::types::MAX_BARS;
use super::validation::validate_bar_index;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarDescriptor {
    index: u8,
    kind: ResourceKind,
    prefetchable: bool,
    size: u64,
    range: CheckedRange,
    /// BAR dwords consumed in the header: 2 for 64-bit memory BARs, otherwise 1.
    slots: u8,
}

impl BarDescriptor {
    pub fn from_resource(bar: &BarResource) -> Result<Self> {
        validate_bar_index(bar.index)?;
        let range = validate_sized_resource(*bar)?;
        let kind = ResourceKind::from_bar_kind(bar.info.kind);
        let range = CheckedRange::from_resource(range)?;
        if range.len() != bar.size {
            return Err(I1Error::BadSize);
        }
        let slots = if kind == ResourceKind::Mmio64 { 2 } else { 1 };
        if usize::from(bar.index) + usize::from(slots) > MAX_BARS {
            return Err(I1Error::InvalidBarIndex);
        }
        Ok(Self {
            index: bar.index,
            kind,
            prefetchable: bar.info.prefetchable,
            size: bar.size,
            range,
            slots,
        })
    }
    pub const fn index(&self) -> u8 {
        self.index
    }
    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }
    pub const fn prefetchable(&self) -> bool {
        self.prefetchable
    }
    pub const fn size(&self) -> u64 {
        self.size
    }
    pub const fn range(&self) -> CheckedRange {
        self.range
    }
    pub const fn slots(&self) -> u8 {
        self.slots
    }
    /// A BAR is naturally aligned to its size, so alignment equals size.
    pub fn descriptor(&self, owner: DeviceId) -> Result<ResourceDescriptor> {
        ResourceDescriptor::new(
            owner,
            self.kind,
            self.range.start(),
            self.size,
            self.prefetchable,
            Some(self.index),
            self.size,
        )
    }
}

/// Decoded BARs of one function. Rejects slot conflicts and overlapping windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarSet {
    bars: [Option<BarDescriptor>; MAX_BARS],
    occupied: u8,
}

impl BarSet {
    pub const fn new() -> Self {
        Self {
            bars: [None; MAX_BARS],
            occupied: 0,
        }
    }
    pub fn insert(&mut self, bar: BarDescriptor) -> Result<()> {
        let first = u32::from(bar.index);
        let mask = ((1u32 << bar.slots) - 1) << first;
        if mask & u32::from(self.occupied) != 0 {
            return Err(I1Error::BarSlotConflict);
        }
        if self.iter().any(|b| b.range.overlaps(bar.range)) {
            return Err(I1Error::BarOverlap);
        }
        self.occupied |= mask as u8;
        self.bars[usize::from(bar.index)] = Some(bar);
        Ok(())
    }
    pub fn get(&self, index: u8) -> Option<&BarDescriptor> {
        self.bars.get(usize::from(index)).and_then(Option::as_ref)
    }
    pub fn iter(&self) -> impl Iterator<Item = &BarDescriptor> {
        self.bars.iter().flatten()
    }
    pub fn len(&self) -> usize {
        self.iter().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for BarSet {
    fn default() -> Self {
        Self::new()
    }
}
