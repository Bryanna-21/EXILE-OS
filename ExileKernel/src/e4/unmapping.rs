//! Range unmapping, frame release and region removal (F4).
//!
//! All checks that can fail benignly (coverage, guard and huge-page boundaries, split
//! budget) run before the first page is touched. After that, a failure can only come
//! from the VM itself (backend, TLB, frame source); in that case the space is marked
//! degraded because pages already removed cannot be cheaply restored.
use super::{
    E4Error,
    address_space::AddressSpace,
    canonical::VaRange,
    page_table,
    region::{Backing, RegionError},
    region_ops,
    scrub::FrameScrubber,
};
use crate::e3::vm::{
    backend::PageTableMemory,
    frame_source::FrameSource,
    geometry::{HUGE_2M, PAGE_SIZE},
    space::VmError,
    tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UnmapReport {
    pub pages: u64,
    pub frames_released: u64,
    pub regions_removed: usize,
    /// F3 still owes table cleanup after this call; `recover`/`reclaim` finishes it.
    pub cleanup_pending: bool,
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    /// Unmaps and removes everything in `range`, which must be tiled by regions.
    pub fn unmap_range(&mut self, range: VaRange) -> Result<UnmapReport, E4Error> {
        self.ensure_may_unmap()?;
        if !self.regions.covered(range) {
            return Err(RegionError::Gap.into());
        }
        // A guard cannot be split, so the range must contain each guard it touches.
        if self
            .regions
            .overlapping(range)
            .any(|r| r.is_guard() && !range.contains_range(r.range))
        {
            return Err(RegionError::GuardRegion.into());
        }
        // A 2 MiB mapping cannot be cut: refuse unless the range contains it whole.
        for rec in self.vm.mappings().filter(|r| r.huge) {
            let leaf = VaRange::new(rec.virtual_address, HUGE_2M)?;
            if leaf.overlaps(range) && !range.contains_range(leaf) {
                return Err(E4Error::HugeBoundary);
            }
        }
        region_ops::check_split_budget(&self.regions, range, &self.ids)?;

        match self.remove_pages(range) {
            Ok(mut report) => {
                if let Err(e) = self.release_guards(range) {
                    self.mark_degraded();
                    return Err(e);
                }
                report.regions_removed =
                    region_ops::remove_range(&mut self.regions, range, &mut self.ids)?;
                if report.cleanup_pending {
                    report.cleanup_pending = self.vm.recover().is_err()
                        || self.vm.health() != crate::e3::vm::space::VmHealth::Healthy;
                }
                self.last_spurious = None;
                Ok(report)
            }
            Err(e) => {
                self.mark_degraded();
                Err(e)
            }
        }
    }

    /// Unmaps the single region that starts exactly at `start`.
    pub fn unmap_region(&mut self, start: u64) -> Result<UnmapReport, E4Error> {
        let range = self.regions.get(start).ok_or(RegionError::NotFound)?.range;
        self.unmap_range(range)
    }

    fn remove_pages(&mut self, range: VaRange) -> Result<UnmapReport, E4Error> {
        let mut report = UnmapReport::default();
        let mut va = range.start();
        while va < range.end() {
            match self.vm.translate(va) {
                Ok(t) => {
                    let huge = t.page_size == HUGE_2M;
                    let outcome = if huge {
                        page_table::unmap_huge_page(&mut self.vm, va)?
                    } else {
                        page_table::unmap_page(&mut self.vm, va)?
                    };
                    report.pages += if huge { HUGE_2M / PAGE_SIZE } else { 1 };
                    if self.release_owned(outcome.page.ownership)? {
                        report.frames_released += 1;
                    }
                    report.cleanup_pending |= outcome.cleanup_pending;
                    va += if huge { HUGE_2M } else { PAGE_SIZE };
                }
                Err(VmError::NotMapped) => {
                    // Only a demand region (not yet touched) or a guard may have holes.
                    // A degraded space is being cleaned up after a failure, so holes
                    // left by that failure are tolerated.
                    let hole_ok = self.degraded
                        || self
                            .regions
                            .find(va)
                            .is_some_and(|r| r.is_guard() || r.backing == Backing::Demand);
                    if !hole_ok {
                        return Err(E4Error::Inconsistent(
                            "a populated region has an unmapped page",
                        ));
                    }
                    va += PAGE_SIZE;
                }
                Err(e) => return Err(E4Error::Vm(e)),
            }
        }
        Ok(report)
    }

    fn release_guards(&mut self, range: VaRange) -> Result<(), E4Error> {
        for i in 0..self.regions.len() {
            let guard_start = self
                .regions
                .at(i)
                .filter(|r| r.is_guard() && range.contains_range(r.range))
                .map(|r| r.range.start());
            if let Some(start) = guard_start {
                self.release_guard_if_reserved(start)?;
            }
        }
        Ok(())
    }
}
