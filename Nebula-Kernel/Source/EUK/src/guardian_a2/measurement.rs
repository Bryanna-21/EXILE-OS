//! Allocation-free region measurement.
//! SPDX-License-Identifier: Apache-2.0

use super::boundary::Boundary;
use super::error::{A2Error, Result};
use super::hash::{binding_digest, content_digest};
use super::region::RegionSpec;
use super::types::{Digest256, RegionId};

/// Read access to region bytes. The production kernel would implement this
/// over an identity-mapped range; A2 ships only a host test adapter, because
/// A2 is dormant and ships no unsafe physical-memory reader.
pub trait MemoryView {
    /// The bytes of `boundary`. Must return `MeasurementUnavailable` if the
    /// range is not readable; must never return a slice of a different length.
    fn read(&self, boundary: &Boundary) -> Result<&[u8]>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measurement {
    pub id: RegionId,
    pub content: Digest256,
    pub binding: Digest256,
}

/// Measures one region. A view that returns the wrong length is treated as a
/// failed measurement, never as a match.
pub fn measure(spec: &RegionSpec, view: &dyn MemoryView) -> Result<Measurement> {
    let bytes = view.read(&spec.boundary())?;
    if u64::try_from(bytes.len()).ok() != Some(spec.boundary().len()) {
        return Err(A2Error::MeasurementUnavailable);
    }
    let content = content_digest(bytes)?;
    let binding = binding_digest(spec, &content)?;
    Ok(Measurement {
        id: spec.id(),
        content,
        binding,
    })
}
