//! Shared validation rules. Every constructor and the audit call the same functions.
use super::address_range::CheckedRange;
use super::error::{I1Error, Result};
use super::resource::ResourceDescriptor;
use super::resource_kind::ResourceKind;
use super::types::MAX_BARS;

pub fn validate_alignment(alignment: u64) -> Result<()> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return Err(I1Error::BadAlignment);
    }
    Ok(())
}

pub fn validate_kind_range(kind: ResourceKind, range: CheckedRange) -> Result<()> {
    if range.space() != kind.space() {
        return Err(I1Error::KindMismatch);
    }
    if range.end() > kind.max_end() {
        return Err(I1Error::OutOfRange);
    }
    Ok(())
}

pub fn validate_bar_index(index: u8) -> Result<()> {
    if usize::from(index) >= MAX_BARS {
        return Err(I1Error::InvalidBarIndex);
    }
    Ok(())
}

pub fn validate_descriptor(d: &ResourceDescriptor) -> Result<()> {
    if !d.owner().is_valid() {
        return Err(I1Error::InvalidDevice);
    }
    CheckedRange::from_resource(d.range().get())?;
    validate_kind_range(d.kind(), d.range())?;
    validate_alignment(d.alignment())?;
    if !d.range().is_aligned(d.alignment())? {
        return Err(I1Error::Misaligned);
    }
    if d.prefetchable() && !d.kind().is_memory() {
        return Err(I1Error::KindMismatch);
    }
    if let Some(i) = d.bar_index() {
        validate_bar_index(i)?;
        if !d.kind().is_bar_backed() {
            return Err(I1Error::KindMismatch);
        }
        let size = d.range().len();
        if !size.is_power_of_two() || size < d.kind().min_size() {
            return Err(I1Error::BadSize);
        }
    }
    Ok(())
}
