//! Transactional 4 KiB mapping with rollback of newly allocated intermediate tables.
use super::{
    backend::PageTableMemory,
    entry::{Entry, UncachedPatConfigured},
    frame_source::FrameSource,
    geometry::{self, PAGE_SIZE, PageMode},
    layout::{self, AddressClass},
    space::{MapOwnership, MappingRecord, Obligation, PageTableVm, VmError},
    tlb::TlbInvalidator,
};
use crate::page_perms::Perms;
impl<F: FrameSource, B: PageTableMemory, T: TlbInvalidator, const N: usize, const M: usize>
    PageTableVm<F, B, T, N, M>
{
    pub fn map_4k(
        &mut self,
        v: u64,
        p: u64,
        perms: Perms,
        ownership: MapOwnership,
    ) -> Result<(), VmError> {
        self.map_4k_kind(v, p, perms, ownership, false)
    }
    /// Maps a borrowed device frame with PCD|PWT (PAT index 3 is UC).
    pub fn map_4k_device(
        &mut self,
        v: u64,
        p: u64,
        perms: Perms,
        ownership: MapOwnership,
        _pat: &UncachedPatConfigured,
    ) -> Result<(), VmError> {
        self.map_4k_kind(v, p, perms, ownership, true)
    }
    fn map_4k_kind(
        &mut self,
        v: u64,
        p: u64,
        perms: Perms,
        ownership: MapOwnership,
        device_memory: bool,
    ) -> Result<(), VmError> {
        self.ensure_active()?;
        if device_memory
            && (perms.user || perms.execute || !matches!(ownership, MapOwnership::Borrowed))
        {
            return Err(VmError::Permission);
        }
        if v & (PAGE_SIZE - 1) != 0 || p & (PAGE_SIZE - 1) != 0 || p == 0 {
            return Err(VmError::Unaligned);
        }
        geometry::indices(PageMode::FourLevel, v).map_err(|_| VmError::NonCanonical)?;
        layout::validate_range(
            v,
            PAGE_SIZE,
            if perms.user {
                AddressClass::User
            } else {
                AddressClass::Kernel
            },
        )
        .map_err(|_| VmError::OutsideLayout)?;
        let end = v.checked_add(PAGE_SIZE).ok_or(VmError::NonCanonical)?;
        if self.guards.blocks(v, end) {
            return Err(VmError::Guarded);
        }
        if perms.validate().is_err() {
            return Err(VmError::Permission);
        }
        if !self.config.nx_supported && !perms.execute {
            return Err(VmError::UnsupportedFeature);
        }
        if p & !geometry::PHYS_ADDR_MASK != 0
            || p.checked_add(PAGE_SIZE)
                .is_none_or(|end| end > self.config.physical_limit())
        {
            return Err(VmError::PhysicalAddress);
        }
        if let MapOwnership::Owned(l) = ownership {
            if l.physical() != p
                || !self.store.validate_data_frame(l)
                || !self.data_frames.iter().any(|x| *x == Some(l))
            {
                return Err(VmError::InvalidOwnership);
            }
        }
        // A leaf must never alias one of this address space's own table frames.
        if self.aliases_table_frame(p, PAGE_SIZE) {
            return Err(VmError::InvalidOwnership);
        }
        if self.mapping_slot(v).is_some() {
            return Err(VmError::Overlap);
        }
        let slot = self.free_mapping_slot()?;
        let ix = geometry::indices(PageMode::FourLevel, v).map_err(|_| VmError::NonCanonical)?;
        // PML4 slot 0 is the shared transitional identity window in an activated
        // U2-derived root; user mappings must begin in a different lower-half slot.
        if self.kernel_template_source.is_some() && ix.pml4 == 0 {
            return Err(VmError::KernelTemplate);
        }
        let indices = [ix.pml4, ix.pdpt, ix.pd];
        let mut table = self.root.physical();
        // Write-ahead ledger: every table is recorded as owed (`Release`) the moment it
        // is allocated, and every link/leaf is recorded as owed (`Write` back to 0) the
        // moment it is written. Any failure runs `abort_transaction`, which verifies the
        // unlink, flushes, and only then releases. Success commits (clears) the ledger.
        for depth in 0..3 {
            let raw = match self.backend.read_entry(table, indices[depth]) {
                Ok(x) => x,
                Err(_) => return self.abort_transaction(VmError::Backend),
            };
            if raw & 1 != 0 {
                let e = match Entry::parse(raw, 4 - depth as u8) {
                    Ok(x) => x,
                    Err(_) => return self.abort_transaction(VmError::Malformed),
                };
                if e.huge_at_level(4 - depth as u8) {
                    return self.abort_transaction(VmError::Overlap);
                }
                if (perms.user && !e.user())
                    || (perms.write && !e.writable())
                    || (perms.execute && !e.executable())
                {
                    return self.abort_transaction(VmError::Permission);
                }
                table = match e.physical() {
                    Ok(x) => x,
                    Err(_) => return self.abort_transaction(VmError::Malformed),
                };
                if self.store.level_for_physical(table) != Some(3 - depth as u8) {
                    return self.abort_transaction(VmError::Malformed);
                }
            } else {
                if raw != 0 {
                    return self.abort_transaction(VmError::Malformed);
                }
                let token = match self.store.allocate(&mut self.backend, 3 - depth as u8) {
                    Ok(t) => t,
                    Err(_) => return self.abort_transaction(VmError::Capacity),
                };
                self.owe(Obligation::Release(token));
                if !self.table_frame_valid(token) {
                    return self.abort_transaction(VmError::PhysicalAddress);
                }
                let entry = match Entry::table(token.physical(), perms.user) {
                    Ok(e) => e.raw(),
                    Err(_) => return self.abort_transaction(VmError::PhysicalAddress),
                };
                if self
                    .backend
                    .write_entry(table, indices[depth], entry)
                    .is_err()
                {
                    return self.abort_transaction(VmError::Backend);
                }
                self.owe(Obligation::Write {
                    table,
                    index: indices[depth],
                    from: entry,
                    to: 0,
                    flush: true,
                });
                table = token.physical();
            }
        }
        let encoded_leaf = if device_memory {
            Entry::device_leaf(p, perms, self.config.nx_supported)
        } else {
            Entry::leaf(p, perms, self.config.nx_supported)
        };
        let leaf = match encoded_leaf {
            Ok(e) => e.raw(),
            Err(_) => return self.abort_transaction(VmError::Permission),
        };
        let old = match self.backend.read_entry(table, ix.pt) {
            Ok(x) => x,
            Err(_) => return self.abort_transaction(VmError::Backend),
        };
        if old & 1 != 0 {
            return self.abort_transaction(VmError::Overlap);
        }
        if old != 0 {
            return self.abort_transaction(VmError::Malformed);
        }
        if self.backend.write_entry(table, ix.pt, leaf).is_err() {
            return self.abort_transaction(VmError::Backend);
        }
        self.owe(Obligation::Write {
            table,
            index: ix.pt,
            from: leaf,
            to: 0,
            flush: true,
        });
        if self.tlb.invalidate_page(v).is_err() {
            // The leaf is written but its invalidation is unconfirmed: the abort path
            // clears it, verifies the clear, and flushes before releasing anything.
            return self.abort_transaction(VmError::TlbUncertain);
        }
        self.commit_transaction();
        self.record(
            slot,
            MappingRecord {
                virtual_address: v,
                physical_address: p,
                permissions: perms,
                ownership,
                huge: false,
            },
        );
        Ok(())
    }
    /// Maps `pages` contiguous borrowed pages, all or nothing. If undoing a partial
    /// range itself fails, the failing unmap leaves the VM explicitly poisoned or
    /// cleanup-pending (see `health`), the already-mapped pages stay recorded, and
    /// the error says which.
    pub fn map_contiguous_borrowed(
        &mut self,
        v: u64,
        p: u64,
        pages: usize,
        perms: Perms,
    ) -> Result<(), VmError> {
        if pages == 0 {
            return Err(VmError::Unaligned);
        }
        let bytes = (pages as u64)
            .checked_mul(PAGE_SIZE)
            .ok_or(VmError::PhysicalAddress)?;
        v.checked_add(bytes).ok_or(VmError::NonCanonical)?;
        p.checked_add(bytes).ok_or(VmError::PhysicalAddress)?;
        if pages > M - self.mapping_len {
            return Err(VmError::Capacity);
        }
        let mut done = 0usize;
        while done < pages {
            let va = v
                .checked_add(done as u64 * PAGE_SIZE)
                .ok_or(VmError::NonCanonical)?;
            let pa = p
                .checked_add(done as u64 * PAGE_SIZE)
                .ok_or(VmError::PhysicalAddress)?;
            if let Err(e) = self.map_4k(va, pa, perms, MapOwnership::Borrowed) {
                for i in (0..done).rev() {
                    let addr = v + i as u64 * PAGE_SIZE;
                    if self.unmap_4k(addr).is_err() {
                        return Err(if self.poisoned {
                            VmError::TlbUncertain
                        } else {
                            VmError::CleanupPending
                        });
                    }
                }
                return Err(e);
            }
            done += 1;
        }
        Ok(())
    }
}
