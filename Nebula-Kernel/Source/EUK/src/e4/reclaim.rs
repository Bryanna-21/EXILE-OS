//! Post-operation verification and cleanup (F4): `verify` and `reclaim`.
//!
//! F3 prunes an empty table as part of the unmap that emptied it, and keeps a ledger
//! of anything it could not release. F4's `reclaim` drives that ledger to empty and
//! then proves the result independently: a raw census of every reachable table must
//! equal both F3's own audit and the number of tables the live mappings require, and
//! no non-root table may be empty. `verify` additionally checks that region metadata
//! and the page tables describe the same address space.
use super::{
    E4Error,
    address_space::AddressSpace,
    page_table_entry::PteKind,
    permissions::Protection,
    region::{Backing, Region},
    scrub::FrameScrubber,
    table_walk::{self, WalkError},
};
use crate::e3::vm::{
    backend::PageTableMemory,
    frame_source::FrameSource,
    geometry::{HUGE_2M, PAGE_SIZE},
    space::{PageTableVm, RecoveryReport, VmError, VmHealth},
    tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsistencyReport {
    pub regions: usize,
    pub pages_mapped: u64,
    pub tables: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReclaimReport {
    pub recovery: RecoveryReport,
    pub consistency: ConsistencyReport,
}

/// Tables a set of mappings requires: the root plus one PDPT per distinct 512 GiB
/// slot, one PD per distinct 1 GiB slot, and one PT per distinct 2 MiB slot that holds
/// at least one 4 KiB leaf.
pub fn expected_tables<F, B, T, const N: usize, const M: usize>(
    vm: &PageTableVm<F, B, T, N, M>,
) -> usize
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
{
    fn distinct(sorted: &[u64]) -> usize {
        let mut n = 0;
        let mut prev = None;
        for &v in sorted {
            if prev != Some(v) {
                n += 1;
                prev = Some(v);
            }
        }
        n
    }
    let mut keys = [0u64; M];
    let mut count_for = |shift: u32, only_4k: bool| -> usize {
        let mut n = 0;
        for r in vm.mappings() {
            if only_4k && r.huge {
                continue;
            }
            keys[n] = r.virtual_address >> shift;
            n += 1;
        }
        keys[..n].sort_unstable();
        distinct(&keys[..n])
    };
    1 + count_for(39, false) + count_for(30, false) + count_for(21, true)
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    /// Checks that regions and page tables agree. Does not change anything.
    pub fn verify(&self) -> Result<ConsistencyReport, E4Error> {
        let mut pages = 0u64;
        for r in self.regions.iter() {
            pages += self.verify_region(r)?;
        }
        // Every mapping must lie inside a region (nothing mapped outside the metadata).
        for rec in self.vm.mappings() {
            let size = if rec.huge { HUGE_2M } else { PAGE_SIZE };
            let inside = self
                .regions
                .find(rec.virtual_address)
                .is_some_and(|r| r.range.contains(rec.virtual_address + size - 1));
            if !inside {
                return Err(E4Error::Inconsistent("a mapping lies outside every region"));
            }
        }
        let census = table_walk::census(&self.vm)?;
        Ok(ConsistencyReport {
            regions: self.regions.len(),
            pages_mapped: pages,
            tables: census.tables,
        })
    }

    fn verify_region(&self, r: &Region) -> Result<u64, E4Error> {
        let half = r.range.half();
        let mut mapped = 0;
        for va in r.range.pages_iter() {
            let t = self.vm.translate(va);
            match (r.kind, r.backing, t) {
                (_, _, Err(VmError::NotMapped)) if r.is_guard() || r.backing == Backing::Demand => {
                }
                (_, _, Ok(_)) if r.is_guard() => {
                    return Err(E4Error::Inconsistent("a guard page is mapped"));
                }
                (_, _, Err(VmError::NotMapped)) => {
                    return Err(E4Error::Inconsistent(
                        "a populated region has an unmapped page",
                    ));
                }
                (_, backing, Ok(t)) => {
                    if Protection::from_perms(t.permissions) != r.prot
                        || t.permissions.user != (half == super::canonical::Half::User)
                    {
                        return Err(E4Error::Inconsistent(
                            "page protection differs from its region",
                        ));
                    }
                    if let Backing::Borrowed { .. } = backing {
                        if r.borrowed_physical(va) != Some(t.physical & !(PAGE_SIZE - 1)) {
                            return Err(E4Error::Inconsistent(
                                "borrowed page points at the wrong frame",
                            ));
                        }
                    }
                    mapped += 1;
                }
                (_, _, Err(e)) => return Err(E4Error::Vm(e)),
            }
        }
        Ok(mapped)
    }

    /// Finishes F3's owed cleanup, then proves tables, ledger and regions agree.
    /// On success a degraded space becomes usable again.
    pub fn reclaim(&mut self) -> Result<ReclaimReport, E4Error> {
        let recovery = if self.vm.health() == VmHealth::Healthy {
            RecoveryReport::default()
        } else {
            self.vm.recover()?
        };
        if self.vm.health() != VmHealth::Healthy {
            return Err(E4Error::RecoveryRequired);
        }
        self.release_stranded()?;
        let owned = self
            .vm
            .mappings()
            .filter(|m| matches!(m.ownership, crate::e3::vm::space::MapOwnership::Owned(_)))
            .count();
        if self.vm.data_frames().count() != owned {
            return Err(E4Error::Inconsistent(
                "tracked data frames do not match owned mappings",
            ));
        }
        let census = table_walk::census(&self.vm)?;
        let audit = self.vm.audit()?;
        if census.tables != audit.tables {
            return Err(E4Error::Inconsistent(
                "raw table census disagrees with the VM audit",
            ));
        }
        if census.empty_tables != 0 {
            return Err(E4Error::Inconsistent(
                "an empty page table was not reclaimed",
            ));
        }
        if census.tables != expected_tables(&self.vm) {
            return Err(E4Error::Inconsistent(
                "table count does not match what the mappings need",
            ));
        }
        let leaves = census.leaves_4k + census.leaves_2m;
        if leaves != self.vm.mapping_count() {
            return Err(E4Error::Inconsistent(
                "leaf count does not match the mapping count",
            ));
        }
        let consistency = self.verify()?;
        self.degraded = false;
        Ok(ReclaimReport {
            recovery,
            consistency,
        })
    }

    /// The deepest present entry kind for `va` (diagnostics and tests).
    pub fn walk_kind(&self, va: u64) -> Result<Option<PteKind>, WalkError> {
        Ok(table_walk::trace(&self.vm, va)?
            .steps()
            .last()
            .map(|s| s.kind))
    }
}
