//! Permission changes on existing 4 KiB mappings, and access checks.
//!
//! `protect_4k` is a write-ahead transaction like `map_4k`/`unmap_4k`: the leaf is
//! rewritten, the old leaf is recorded as owed *before* the invalidation is
//! attempted, and a failure restores the old entry (verified) and flushes before
//! reporting. A permission change therefore can never silently leave a stale
//! translation: either the new entry is installed AND its invalidation was issued,
//! or the old entry is verifiably back AND a flush was issued.
//!
//! Also here: the physical-alias guard shared by every mapping path. A leaf must
//! never point at one of this address space's own page-table frames, otherwise a
//! writable mapping of a table would let its user rewrite the translation structure.
use super::{
    backend::PageTableMemory,
    entry::Entry,
    frame_source::FrameSource,
    geometry::{self, PAGE_SIZE, PageMode},
    space::{Obligation, PageTableVm, VmError},
    tlb::TlbInvalidator,
    translate::Translation,
};
use crate::page_perms::Perms;

/// What an access needs from a translation. Supervisor reads of user pages are
/// allowed (SMAP is not modelled); a user access needs the user bit at every level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccessRequest {
    pub write: bool,
    pub execute: bool,
    pub user: bool,
}

impl<F: FrameSource, B: PageTableMemory, T: TlbInvalidator, const N: usize, const M: usize>
    PageTableVm<F, B, T, N, M>
{
    /// Replaces the permissions of the 4 KiB mapping at `v`; returns the previous ones.
    ///
    /// The user/supervisor class cannot change (the mapping would belong to the other
    /// half of the address space). Write+execute, empty permissions and a missing NX
    /// capability are refused before anything is touched. Identical permissions are a
    /// verified no-op that records no invalidation. Huge mappings must be split first.
    pub fn protect_4k(&mut self, v: u64, perms: Perms) -> Result<Perms, VmError> {
        self.ensure_active()?;
        if v & (PAGE_SIZE - 1) != 0 {
            return Err(VmError::Unaligned);
        }
        geometry::indices(PageMode::FourLevel, v).map_err(|_| VmError::NonCanonical)?;
        let slot = self.mapping_slot(v).ok_or(VmError::NotMapped)?;
        let rec = self.mappings[slot].ok_or(VmError::NotMapped)?;
        if rec.huge {
            return Err(VmError::Malformed);
        }
        if perms.user != rec.permissions.user {
            return Err(VmError::OutsideLayout);
        }
        if perms.validate().is_err() {
            return Err(VmError::Permission);
        }
        if !self.config.nx_supported && !perms.execute {
            return Err(VmError::UnsupportedFeature);
        }
        let old = Entry::leaf(
            rec.physical_address,
            rec.permissions,
            self.config.nx_supported,
        )
        .map_err(|_| VmError::Malformed)?
        .raw();
        let new = Entry::leaf(rec.physical_address, perms, self.config.nx_supported)
            .map_err(|_| VmError::Permission)?
            .raw();
        let w = self.walk(v)?;
        if w.leaf_level != 1 || w.entry != old {
            // The record and the hardware tables disagree: change nothing.
            return Err(VmError::Malformed);
        }
        if new == old {
            return Ok(rec.permissions);
        }
        self.backend
            .write_entry(w.table, w.index, new)
            .map_err(|_| VmError::Backend)?;
        // Restoring the old leaf changes what the hardware may reach, so it needs a flush.
        self.owe(Obligation::Write {
            table: w.table,
            index: w.index,
            from: new,
            to: old,
            flush: true,
        });
        if self.tlb.invalidate_page(v).is_err() {
            return self.abort_transaction(VmError::TlbUncertain);
        }
        self.commit_transaction();
        if let Some(r) = self.mappings[slot].as_mut() {
            r.permissions = perms;
        }
        Ok(rec.permissions)
    }

    /// Translates `v` and checks the effective (all-level) permissions against `req`.
    pub fn check_access(&self, v: u64, req: AccessRequest) -> Result<Translation, VmError> {
        if req.write && req.execute {
            return Err(VmError::Permission);
        }
        let t = self.translate(v)?;
        let p = t.permissions;
        if (req.user && !p.user) || (req.write && !p.write) || (req.execute && !p.execute) {
            return Err(VmError::Permission);
        }
        Ok(t)
    }

    /// True when `[start, start+len)` overlaps a frame that currently holds one of this
    /// address space's page tables (live, or detached but not yet returned).
    pub(super) fn aliases_table_frame(&self, start: u64, len: u64) -> bool {
        let Some(end) = start.checked_add(len) else {
            return true;
        };
        let mut p = start & !(PAGE_SIZE - 1);
        while p < end {
            if self.store.contains(p) || self.store.pending_contains(p) {
                return true;
            }
            p += PAGE_SIZE;
        }
        false
    }
}
