//! Unmap a 4 KiB leaf and reclaim empty tables only after local invalidation.
use super::{
    backend::PageTableMemory,
    entry::Entry,
    frame_source::FrameSource,
    geometry::{self, PageMode},
    space::{Obligation, PageTableVm, UnmappedPage, VmError},
    table_store::TableToken,
    tlb::TlbInvalidator,
};

impl<F: FrameSource, B: PageTableMemory, T: TlbInvalidator, const N: usize, const M: usize>
    PageTableVm<F, B, T, N, M>
{
    pub fn unmap_4k(&mut self, v: u64) -> Result<UnmappedPage, VmError> {
        self.ensure_active()?;

        let slot = self.mapping_slot(v).ok_or(VmError::NotMapped)?;
        let rec = self.mappings[slot].ok_or(VmError::NotMapped)?;
        if rec.huge {
            return Err(VmError::Malformed);
        }

        let ix = geometry::indices(PageMode::FourLevel, v).map_err(|_| VmError::NonCanonical)?;
        let indices = [ix.pml4, ix.pdpt, ix.pd, ix.pt];
        let mut tables = [self.root.physical(); 4];

        for depth in 0..3 {
            let raw = self
                .backend
                .read_entry(tables[depth], indices[depth])
                .map_err(|_| VmError::Backend)?;
            let e = Entry::parse(raw, 4 - depth as u8).map_err(|_| VmError::Malformed)?;

            if e.huge_at_level(4 - depth as u8) {
                return Err(VmError::Malformed);
            }

            tables[depth + 1] = e.physical().map_err(|_| VmError::Malformed)?;

            if self.store.level_for_physical(tables[depth + 1]) != Some(3 - depth as u8) {
                return Err(VmError::Malformed);
            }
        }

        let leaf = self
            .backend
            .read_entry(tables[3], ix.pt)
            .map_err(|_| VmError::Backend)?;
        Entry::parse(leaf, 1).map_err(|_| VmError::Malformed)?;

        if leaf & super::geometry::PHYS_ADDR_MASK != rec.physical_address {
            return Err(VmError::Malformed);
        }

        self.backend
            .write_entry(tables[3], ix.pt, 0)
            .map_err(|_| VmError::Backend)?;
        // Write-ahead: until commit, the leaf and every pruned link are owed back. The
        // restored values equal what the TLB may still cache, so a leaf restore needs no
        // flush; restored parent links get a conservative flush (as before).
        self.owe(Obligation::Write {
            table: tables[3],
            index: ix.pt,
            from: 0,
            to: leaf,
            flush: false,
        });
        if self.tlb.invalidate_page(v).is_err() {
            return self.abort_transaction(VmError::TlbUncertain);
        }

        let mut pruned: [Option<TableToken>; 3] = [None; 3];
        let mut count = 0usize;

        for depth in (1..=3).rev() {
            let child = tables[depth];
            let mut empty = true;

            for i in 0..512 {
                match self.backend.read_entry(child, i) {
                    Ok(0) => {}
                    Ok(x) if x & 1 != 0 => {
                        empty = false;
                        break;
                    }
                    Ok(_) => return self.abort_transaction(VmError::Malformed),
                    Err(_) => return self.abort_transaction(VmError::Backend),
                }
            }

            if !empty {
                break;
            }

            let parent = tables[depth - 1];
            let index = indices[depth - 1];

            let old = match self.backend.read_entry(parent, index) {
                Ok(x) => x,
                Err(_) => return self.abort_transaction(VmError::Backend),
            };
            let token = match self.store.token_for_physical(child) {
                Some(x) => x,
                None => return self.abort_transaction(VmError::Malformed),
            };
            if self.backend.write_entry(parent, index, 0).is_err() {
                return self.abort_transaction(VmError::Backend);
            }
            self.owe(Obligation::Write {
                table: parent,
                index,
                from: 0,
                to: old,
                flush: true,
            });
            pruned[count] = Some(token);
            count += 1;
        }

        if count > 0 && self.tlb.invalidate_all().is_err() {
            return self.abort_transaction(VmError::TlbUncertain);
        }

        // Commit point: the mapping is detached and translations are invalidated. The
        // restore obligations are discharged; the detached tables are now owed to the
        // frame source. If any release fails the VM reports `Table` and keeps every
        // unreleased table in the ledger (health() == CleanupPending) for `recover`.
        self.commit_transaction();
        let _ = self.forget(slot);
        for token in pruned[..count].iter().flatten() {
            self.owe(Obligation::Release(*token));
        }
        if self.recover().is_err() {
            return Err(VmError::Table);
        }

        Ok(UnmappedPage {
            virtual_address: v,
            physical_address: rec.physical_address,
            permissions: rec.permissions,
            ownership: rec.ownership,
        })
    }
}
