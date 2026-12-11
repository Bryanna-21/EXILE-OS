//! BAR decoding for I1. The arithmetic is G2's `decode_sized_bar`; nothing is re-implemented
//! here. This module never touches PCI configuration space: sizing masks are *inputs* that a
//! separately authorized probe supplied, and G1's read-only inventory is used to cross-check
//! them. It does not write registers, disable decode, or enable bus mastering.
use crate::g2::bar::{decode_sized_bar, inspect_function};
use crate::pci::PciFunction;

use super::bar::{BarDescriptor, BarSet};
use super::error::{I1Error, Result};
use super::resource_kind::ResourceKind;
use super::types::MAX_BARS;

/// Raw BAR dwords. `high`/`mask_high` are present only for a 64-bit BAR's upper dword; the
/// caller must not also supply a raw entry for the consumed upper slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawBar {
    pub index: u8,
    pub low: u32,
    pub high: Option<u32>,
    pub mask_low: u32,
    pub mask_high: Option<u32>,
}

/// Decode one BAR. `Ok(None)` means the BAR is unimplemented (G2 semantics).
pub fn decode_raw_bar(raw: &RawBar) -> Result<Option<BarDescriptor>> {
    match decode_sized_bar(raw.index, raw.low, raw.high, raw.mask_low, raw.mask_high)? {
        None => Ok(None),
        Some(resource) => Ok(Some(BarDescriptor::from_resource(&resource)?)),
    }
}

pub fn decode_bar_set(raws: &[RawBar]) -> Result<BarSet> {
    if raws.len() > MAX_BARS {
        return Err(I1Error::InvalidBarIndex);
    }
    let mut set = BarSet::new();
    for raw in raws {
        if let Some(bar) = decode_raw_bar(raw)? {
            set.insert(bar)?;
        }
    }
    Ok(set)
}

/// A BAR G1 observed but could not size. Never reservable: I1 will not guess a length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsizedBar {
    pub index: u8,
    pub base: u64,
    pub kind: ResourceKind,
    pub prefetchable: bool,
}

pub fn unsized_bars(function: &PciFunction) -> [Option<UnsizedBar>; MAX_BARS] {
    let mut out = [None; MAX_BARS];
    for (i, bar) in inspect_function(function).iter().enumerate() {
        if let Some(b) = bar {
            out[i] = Some(UnsizedBar {
                index: b.index,
                base: b.base,
                kind: ResourceKind::from_bar_kind(b.kind),
                prefetchable: b.prefetchable,
            });
        }
    }
    out
}

/// Every BAR G1 reported must be present in `set` with the same base, kind and prefetch bit,
/// and `set` must contain nothing G1 did not report. Disagreement means the caller-supplied
/// sizing data does not describe this function.
pub fn cross_check_with_g1(function: &PciFunction, set: &BarSet) -> Result<()> {
    let g1 = unsized_bars(function);
    for (i, observed) in g1.iter().enumerate() {
        let index = i as u8;
        match (observed, set.get(index)) {
            (Some(o), Some(b)) => {
                if o.base != b.range().start()
                    || o.kind != b.kind()
                    || o.prefetchable != b.prefetchable()
                {
                    return Err(I1Error::G1Mismatch);
                }
            }
            (None, None) => {}
            // G1 leaves a 64-bit BAR's upper dword as `None`, and so does `BarSet`, so any
            // remaining asymmetry means the sizing data does not describe this function.
            (Some(_), None) | (None, Some(_)) => return Err(I1Error::G1Mismatch),
        }
    }
    Ok(())
}
