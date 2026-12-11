//! Fixed-capacity, generation-checked reservation registry.
//!
//! A successful reservation records a validated range in I1's own table. It does not map
//! memory, program a register, perform port I/O, enable bus mastering or start a driver; the
//! `g3::policy` gate that every reservation passes through keeps those operations denied.
use crate::g3::policy::{Operation, authorize};

use super::error::{I1Error, Result};
use super::generation::{Generation, SlotGeneration};
use super::ownership::{RamGuard, check_caller};
use super::reservation::{
    ReservationHandle, ReservationRecord, ReservationRequest, conflicts, is_duplicate,
};
use super::resource::ResourceDescriptor;
use super::resource_table::OwnerIndex;
use super::statistics::{DiagnosticSnapshot, Stats, bump};
use super::types::{HolderId, ReservationState, ResourceId, Sharing};

#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub(crate) generation: SlotGeneration,
    pub(crate) record: Option<ReservationRecord>,
}

/// Copy of what a pending release needs; produced by `begin_release`.
#[derive(Debug, Clone, Copy)]
pub struct PendingRelease {
    pub id: ResourceId,
    pub descriptor: ResourceDescriptor,
    pub sharing: Sharing,
}

pub struct ResourceRegistry<const N: usize> {
    tag: u32,
    slots: [Slot; N],
    owners: OwnerIndex<N>,
    live: u16,
    stats: Stats,
}

impl<const N: usize> ResourceRegistry<N> {
    /// `tag` distinguishes registries so a handle from one is rejected by another.
    pub const fn new(tag: u32) -> Self {
        Self::with_generation_floor(tag, Generation::FIRST)
    }
    /// Start every slot at `floor` (restore from a snapshot, or exercise exhaustion).
    pub const fn with_generation_floor(tag: u32, floor: Generation) -> Self {
        Self {
            tag,
            slots: [Slot {
                generation: SlotGeneration::starting_at(floor),
                record: None,
            }; N],
            owners: OwnerIndex::new(),
            live: 0,
            stats: Stats {
                reserve_attempts: 0,
                reserve_ok: 0,
                rejected_invalid: 0,
                rejected_policy: 0,
                rejected_conflict: 0,
                rejected_ram_overlap: 0,
                rejected_exhausted: 0,
                release_ok: 0,
                release_rejected: 0,
                release_partial_failures: 0,
                recovered: 0,
                stale_rejections: 0,
                retired_slots: 0,
                high_water: 0,
            },
        }
    }

    pub const fn capacity(&self) -> usize {
        N
    }
    pub const fn live(&self) -> u16 {
        self.live
    }
    pub const fn stats(&self) -> &Stats {
        &self.stats
    }
    pub const fn owners(&self) -> &OwnerIndex<N> {
        &self.owners
    }
    pub const fn tag(&self) -> u32 {
        self.tag
    }
    pub fn reservations_of(&self, device: crate::e2::device_id::DeviceId) -> u16 {
        self.owners.count(device)
    }

    pub fn reserve<G: RamGuard>(
        &mut self,
        req: ReservationRequest,
        guard: &G,
    ) -> Result<ReservationHandle> {
        bump(&mut self.stats.reserve_attempts);
        let result = self.reserve_inner(req, guard);
        match &result {
            Ok(_) => bump(&mut self.stats.reserve_ok),
            Err(I1Error::PolicyDenied) => bump(&mut self.stats.rejected_policy),
            Err(I1Error::Conflict | I1Error::Duplicate) => bump(&mut self.stats.rejected_conflict),
            Err(I1Error::RamOverlap) => bump(&mut self.stats.rejected_ram_overlap),
            Err(I1Error::TableFull | I1Error::QuotaExceeded) => {
                bump(&mut self.stats.rejected_exhausted)
            }
            Err(_) => bump(&mut self.stats.rejected_invalid),
        }
        result
    }

    fn reserve_inner<G: RamGuard>(
        &mut self,
        req: ReservationRequest,
        guard: &G,
    ) -> Result<ReservationHandle> {
        authorize(Operation::ReserveResource).map_err(|_| I1Error::PolicyDenied)?;
        let d = req.descriptor;
        d.revalidate()?;
        let r = d.range();
        if guard.overlaps_ram(r.space(), r.start(), r.end()) {
            return Err(I1Error::RamOverlap);
        }
        for slot in &self.slots {
            if let Some(rec) = &slot.record {
                if conflicts(&d, req.sharing, &rec.descriptor, rec.sharing) {
                    return Err(if is_duplicate(&d, &rec.descriptor) {
                        I1Error::Duplicate
                    } else {
                        I1Error::Conflict
                    });
                }
            }
        }
        let index = self
            .slots
            .iter()
            .position(|s| s.record.is_none() && !s.generation.is_retired())
            .ok_or(I1Error::TableFull)?;
        self.owners.increment(d.owner())?;
        let id = ResourceId {
            slot: u16::try_from(index).map_err(|_| I1Error::TableFull)?,
            generation: self.slots[index].generation.current(),
        };
        self.slots[index].record = Some(ReservationRecord {
            id,
            descriptor: d,
            holder: req.holder,
            sharing: req.sharing,
            state: ReservationState::Active,
        });
        self.live += 1;
        self.stats.high_water = self.stats.high_water.max(u32::from(self.live));
        Ok(ReservationHandle {
            tag: self.tag,
            id,
            device: d.owner(),
            holder: req.holder,
        })
    }

    /// Validate a handle against this registry. Rejection reasons are deterministic.
    fn locate(&mut self, handle: &ReservationHandle) -> Result<usize> {
        let found = (|| {
            if handle.tag != self.tag {
                return Err(I1Error::ForeignHandle);
            }
            let i = usize::from(handle.id.slot);
            let slot = self.slots.get(i).ok_or(I1Error::StaleHandle)?;
            if !slot.generation.matches(handle.id.generation) {
                return Err(I1Error::StaleHandle);
            }
            let rec = slot.record.as_ref().ok_or(I1Error::StaleHandle)?;
            if rec.id != handle.id || rec.descriptor.owner() != handle.device {
                return Err(I1Error::StaleHandle);
            }
            Ok(i)
        })();
        if matches!(found, Err(I1Error::StaleHandle | I1Error::ForeignHandle)) {
            bump(&mut self.stats.stale_rejections);
        }
        found
    }

    pub fn record(&mut self, handle: &ReservationHandle) -> Result<&ReservationRecord> {
        let i = self.locate(handle)?;
        self.slots[i].record.as_ref().ok_or(I1Error::StaleHandle)
    }

    /// Phase one of release: authenticate the caller and mark the record `ReleasePending`.
    /// Idempotent while pending, so a failed external release can be retried with the same
    /// handle. Nothing is discarded here.
    pub fn begin_release(
        &mut self,
        handle: &ReservationHandle,
        caller: HolderId,
    ) -> Result<PendingRelease> {
        let i = match self.locate(handle) {
            Ok(i) => i,
            Err(e) => {
                bump(&mut self.stats.release_rejected);
                return Err(e);
            }
        };
        let rec = self.slots[i].record.as_mut().ok_or(I1Error::StaleHandle)?;
        if let Err(e) = check_caller(rec.holder, handle.holder, caller) {
            bump(&mut self.stats.release_rejected);
            return Err(e);
        }
        rec.state = ReservationState::ReleasePending;
        Ok(PendingRelease {
            id: rec.id,
            descriptor: rec.descriptor,
            sharing: rec.sharing,
        })
    }

    /// Phase two: the external release succeeded, so drop the record and advance the slot
    /// generation. Slot exhaustion retires the slot but does not fail the release.
    pub fn finish_release(&mut self, id: ResourceId) -> Result<()> {
        let i = usize::from(id.slot);
        let slot = self.slots.get_mut(i).ok_or(I1Error::StaleHandle)?;
        if !slot.generation.matches(id.generation) {
            return Err(I1Error::StaleHandle);
        }
        match &slot.record {
            Some(r) if r.id == id && r.state == ReservationState::ReleasePending => {}
            Some(_) => return Err(I1Error::InvalidState),
            None => return Err(I1Error::StaleHandle),
        }
        let owner = slot
            .record
            .as_ref()
            .map(|r| r.descriptor.owner())
            .ok_or(I1Error::StaleHandle)?;
        self.owners.decrement(owner)?;
        slot.record = None;
        self.live -= 1;
        if slot.generation.advance().is_err() {
            bump(&mut self.stats.retired_slots);
        }
        bump(&mut self.stats.release_ok);
        Ok(())
    }

    pub(crate) fn note_partial_failure(&mut self) {
        bump(&mut self.stats.release_partial_failures);
    }
    pub(crate) fn note_recovered(&mut self) {
        bump(&mut self.stats.recovered);
    }

    /// Pending release at slot index `i`, if any (used by recovery).
    pub fn pending_at(&self, i: usize) -> Option<PendingRelease> {
        let rec = self.slots.get(i)?.record.as_ref()?;
        (rec.state == ReservationState::ReleasePending).then_some(PendingRelease {
            id: rec.id,
            descriptor: rec.descriptor,
            sharing: rec.sharing,
        })
    }
    pub fn pending_count(&self) -> u16 {
        self.slots
            .iter()
            .filter(|s| {
                s.record
                    .is_some_and(|r| r.state == ReservationState::ReleasePending)
            })
            .count() as u16
    }
    pub fn retired_count(&self) -> u16 {
        self.slots
            .iter()
            .filter(|s| s.generation.is_retired())
            .count() as u16
    }

    /// Read-only view of slot `i` for the audit.
    pub fn slot_view(&self, i: usize) -> Option<(SlotGeneration, Option<&ReservationRecord>)> {
        self.slots.get(i).map(|s| (s.generation, s.record.as_ref()))
    }

    pub fn snapshot(&self) -> DiagnosticSnapshot {
        DiagnosticSnapshot {
            capacity: N as u16,
            live: self.live,
            pending_release: self.pending_count(),
            retired_slots: self.retired_count(),
            devices: self.owners.devices() as u16,
            stats: self.stats,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_slot_mut(&mut self, i: usize) -> &mut Slot {
        &mut self.slots[i]
    }
    #[cfg(test)]
    pub(crate) fn test_live_mut(&mut self) -> &mut u16 {
        &mut self.live
    }
    #[cfg(test)]
    pub(crate) fn test_owners_mut(&mut self) -> &mut OwnerIndex<N> {
        &mut self.owners
    }
}
