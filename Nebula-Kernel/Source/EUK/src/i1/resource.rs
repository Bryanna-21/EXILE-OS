//! Checked resource descriptor. Fields are private so only validated values exist.
use crate::e2::device_id::DeviceId;
use crate::g2::resource::AddressSpace;

use super::address_range::CheckedRange;
use super::error::Result;
use super::resource_kind::ResourceKind;
use super::validation::validate_descriptor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceDescriptor {
    owner: DeviceId,
    kind: ResourceKind,
    range: CheckedRange,
    prefetchable: bool,
    bar_index: Option<u8>,
    alignment: u64,
}

impl ResourceDescriptor {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        owner: DeviceId,
        kind: ResourceKind,
        start: u64,
        len: u64,
        prefetchable: bool,
        bar_index: Option<u8>,
        alignment: u64,
    ) -> Result<Self> {
        let space: AddressSpace = kind.space();
        let range = CheckedRange::new(space, start, len)?;
        let d = Self {
            owner,
            kind,
            range,
            prefetchable,
            bar_index,
            alignment,
        };
        validate_descriptor(&d)?;
        Ok(d)
    }
    /// Re-run all validation (used by the audit to catch corrupted records).
    pub fn revalidate(&self) -> Result<()> {
        validate_descriptor(self)
    }
    pub const fn owner(&self) -> DeviceId {
        self.owner
    }
    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }
    pub const fn range(&self) -> CheckedRange {
        self.range
    }
    pub const fn prefetchable(&self) -> bool {
        self.prefetchable
    }
    pub const fn bar_index(&self) -> Option<u8> {
        self.bar_index
    }
    pub const fn alignment(&self) -> u64 {
        self.alignment
    }
}
