//! Bounded runtime integrity registry.
//! SPDX-License-Identifier: Apache-2.0

use super::error::{A2Error, Result};
use super::region::RegionSpec;
use super::types::{MAX_REGIONS, RegionId};

/// Fixed-capacity registry. Entries are never removed (a revoked region keeps
/// its identifier forever), so slot indices are stable and ids unique.
#[derive(Debug)]
pub struct Registry {
    slots: [Option<RegionSpec>; MAX_REGIONS],
    len: usize,
    sealed: bool,
}

impl Registry {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_REGIONS],
            len: 0,
            sealed: false,
        }
    }

    pub const fn capacity(&self) -> usize {
        MAX_REGIONS
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn is_sealed(&self) -> bool {
        self.sealed
    }

    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Registers a spec and returns its slot. Rejects: sealed registry,
    /// duplicate id, any overlap with an existing region (no overlap policy
    /// exists), and exhaustion.
    pub fn register(&mut self, spec: RegionSpec) -> Result<usize> {
        if self.sealed {
            return Err(A2Error::RegistrySealed);
        }
        for existing in self.slots.iter().flatten() {
            if existing.id() == spec.id() {
                return Err(A2Error::DuplicateRegion);
            }
            if existing.boundary().overlaps(spec.boundary()) {
                return Err(A2Error::OverlappingRegion);
            }
        }
        let slot = self.len;
        let cell = self.slots.get_mut(slot).ok_or(A2Error::RegistryFull)?;
        *cell = Some(spec);
        self.len = slot.checked_add(1).ok_or(A2Error::RegistryFull)?;
        Ok(slot)
    }

    pub fn slot_of(&self, id: RegionId) -> Option<usize> {
        self.slots
            .iter()
            .position(|s| matches!(s, Some(spec) if spec.id() == id))
    }

    pub fn get(&self, id: RegionId) -> Option<&RegionSpec> {
        self.slots.iter().flatten().find(|s| s.id() == id)
    }

    pub fn get_slot(&self, slot: usize) -> Option<&RegionSpec> {
        self.slots.get(slot).and_then(|s| s.as_ref())
    }

    /// Region containing `addr`, if any.
    pub fn lookup_addr(&self, addr: u64) -> Option<&RegionSpec> {
        self.slots
            .iter()
            .flatten()
            .find(|s| s.boundary().contains(addr))
    }

    pub fn iter(&self) -> impl Iterator<Item = &RegionSpec> {
        self.slots.iter().flatten()
    }
}
