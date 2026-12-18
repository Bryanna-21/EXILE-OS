//! Region creation and eager/demand population (F4).
//!
//! Order of work for `map_region`, chosen so a failure at any step leaves nothing
//! behind: policy check -> overlap and capacity check -> table-quota pre-flight ->
//! page population (rolled back page by page on failure) -> metadata insert last.
use super::{
    E4Error,
    address_space::AddressSpace,
    canonical::VaRange,
    guard,
    permissions::Protection,
    region::{Backing, Region, RegionId, RegionKind},
    scrub::FrameScrubber,
    table_allocator,
};
use crate::e3::vm::{
    backend::PageTableMemory,
    frame_source::FrameSource,
    geometry::{HUGE_2M, PAGE_SIZE},
    space::MapOwnership,
    tlb::TlbInvalidator,
};
use crate::page_perms::Perms;

/// A request to create a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewRegion {
    pub range: VaRange,
    pub prot: Protection,
    pub kind: RegionKind,
    pub backing: Backing,
    /// Map a `Borrowed` region with 2 MiB leaves. Start, length and physical base must
    /// all be 2 MiB aligned.
    pub huge: bool,
}

impl NewRegion {
    pub const fn new(range: VaRange, prot: Protection, kind: RegionKind, backing: Backing) -> Self {
        Self {
            range,
            prot,
            kind,
            backing,
            huge: false,
        }
    }
    pub const fn guard(range: VaRange) -> Self {
        Self::new(range, Protection::NONE, RegionKind::Guard, Backing::None)
    }
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    pub fn map_region(&mut self, new: NewRegion) -> Result<RegionId, E4Error> {
        self.ensure_live()?;
        if new.huge {
            let aligned = new.range.start() % HUGE_2M == 0 && new.range.len() % HUGE_2M == 0;
            let Backing::Borrowed { phys_base } = new.backing else {
                return Err(E4Error::Config("huge regions must be borrowed"));
            };
            if !aligned || phys_base % HUGE_2M != 0 {
                return Err(E4Error::Config("huge region must be 2 MiB aligned"));
            }
        }
        // Validate before consuming an id or touching anything.
        let probe = Region::new(
            super::region::RegionIds::new().alloc()?,
            self.handle,
            new.range,
            new.prot,
            new.kind,
            new.backing,
        );
        self.policy.validate(&probe)?;
        if self.regions.would_overlap(new.range) {
            return Err(super::region::RegionError::Overlap.into());
        }
        if self.regions.free_slots() == 0 {
            return Err(super::region::RegionError::Capacity.into());
        }
        let region = Region {
            id: self.ids.alloc()?,
            ..probe
        };
        self.populate(&region, new.huge)?;
        self.regions.insert(region).map_err(|e| {
            // Defensive invariant failure: mappings may remain without region metadata.
            self.degraded = true;
            E4Error::Region(e)
        })?;
        Ok(region.id)
    }

    /// Creates a guard region directly below a stack region and returns both ids
    /// (guard first). If the stack cannot be created the guard is removed again.
    pub fn map_guarded_stack(
        &mut self,
        stack_start: u64,
        stack_pages: u64,
        guard_pages: u64,
        backing: Backing,
    ) -> Result<(RegionId, RegionId), E4Error> {
        if self.regions.free_slots() < 2 {
            return Err(super::region::RegionError::Capacity.into());
        }
        let layout = guard::plan_guarded_stack(stack_start, stack_pages, guard_pages)?;
        let guard_id = self.map_region(NewRegion::guard(layout.guard))?;
        match self.map_region(NewRegion::new(
            layout.stack,
            Protection::RW,
            RegionKind::Stack,
            backing,
        )) {
            Ok(stack_id) => Ok((guard_id, stack_id)),
            Err(e) => {
                // Roll the guard back. If even that fails the space is degraded.
                if self.unmap_range(layout.guard).is_err() {
                    self.mark_degraded();
                }
                Err(e)
            }
        }
    }

    fn populate(&mut self, region: &Region, huge: bool) -> Result<(), E4Error> {
        match (region.kind, region.backing) {
            (RegionKind::Guard, _) => {
                self.vm
                    .reserve_guard(region.range.start(), region.range.end())?;
                Ok(())
            }
            (_, Backing::Demand) => Ok(()),
            _ => {
                table_allocator::preflight(&self.vm, &self.quota, region.range)?;
                let perms = region.prot.to_perms(region.range.half())?;
                let step = if huge { HUGE_2M } else { PAGE_SIZE };
                let mut done = 0u64;
                let mut va = region.range.start();
                while va < region.range.end() {
                    if let Err(e) = self.map_one(region, va, perms, huge) {
                        self.undo_population(region.range.start(), done, step, huge);
                        return Err(e);
                    }
                    done += 1;
                    va += step;
                }
                Ok(())
            }
        }
    }

    /// Maps one page (or one 2 MiB leaf) of `region`.
    pub(super) fn map_one(
        &mut self,
        region: &Region,
        va: u64,
        perms: Perms,
        huge: bool,
    ) -> Result<(), E4Error> {
        match region.backing {
            Backing::Anonymous | Backing::Demand => self.map_anonymous_page(va, perms),
            Backing::Borrowed { .. } => {
                let pa = region
                    .borrowed_physical(va)
                    .ok_or(E4Error::Inconsistent("borrowed page outside its region"))?;
                if huge {
                    super::page_table::map_huge_page(&mut self.vm, va, pa, perms)?;
                } else {
                    super::page_table::map_page(
                        &mut self.vm,
                        va,
                        pa,
                        perms,
                        MapOwnership::Borrowed,
                    )?;
                }
                Ok(())
            }
            Backing::None => Err(E4Error::Inconsistent("a guard region has no pages")),
        }
    }

    /// Allocates, zeroes and maps one anonymous page. If initial scrubbing fails,
    /// cleanup is retried; failed cleanup retains ownership and degrades the space.
    pub(super) fn map_anonymous_page(&mut self, va: u64, perms: Perms) -> Result<(), E4Error> {
        let lease = self.vm.allocate_frame()?;
        if let Err(e) = self.scrub(lease) {
            let _ = self.give_back(lease);
            return Err(e);
        }
        match super::page_table::map_page(
            &mut self.vm,
            va,
            lease.physical(),
            perms,
            MapOwnership::Owned(lease),
        ) {
            Ok(()) => Ok(()),
            Err(e) => {
                // If the mapping is in fact present the lease is owned by it and must
                // not be released here; the verified helper reports that as Malformed.
                match self.vm.translate(va) {
                    Err(crate::e3::vm::space::VmError::NotMapped) => {
                        self.give_back(lease)?;
                    }
                    _ => {
                        self.mark_degraded();
                    }
                }
                Err(E4Error::Vm(e))
            }
        }
    }

    fn give_back(&mut self, lease: crate::e3::vm::frame_source::FrameLease) -> Result<(), E4Error> {
        if let Err(e) = self.scrub(lease) {
            self.mark_degraded();
            return Err(e);
        }
        self.vm.release_frame(lease).map_err(|e| {
            self.mark_degraded();
            E4Error::Vm(e)
        })
    }
    /// Unmaps the first `count` pages (or leaves) of a failed population.
    fn undo_population(&mut self, start: u64, count: u64, step: u64, huge: bool) {
        for i in 0..count {
            let va = start + i * step;
            let outcome = if huge {
                super::page_table::unmap_huge_page(&mut self.vm, va)
            } else {
                super::page_table::unmap_page(&mut self.vm, va)
            };
            match outcome {
                Ok(o) => {
                    if self.release_owned(o.page.ownership).is_err() {
                        self.mark_degraded();
                    }
                    if o.cleanup_pending && self.vm.recover().is_err() {
                        self.mark_degraded();
                    }
                }
                Err(_) => self.mark_degraded(),
            }
        }
    }
}
