//! Protection changes over a range, with rollback (F4).
//!
//! Policy and metadata budgets are checked first. Then each mapped page is changed
//! through F3's `protect_4k` (which orders the write before its invalidation and rolls
//! itself back). If a later page fails, the pages already changed are put back to
//! their region's previous protection; if that rollback fails the space is degraded.
//! Region metadata is edited only after every page succeeded.
use super::{
    E4Error, address_space::AddressSpace, canonical::VaRange, page_table, permissions::Protection,
    region::RegionError, region_ops, scrub::FrameScrubber,
};
use crate::e3::vm::{
    backend::PageTableMemory, frame_source::FrameSource, geometry::HUGE_2M, tlb::TlbInvalidator,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProtectReport {
    pub pages_changed: u64,
    pub regions_changed: usize,
}

impl<F, B, T, Z, const N: usize, const M: usize, const R: usize> AddressSpace<F, B, T, Z, N, M, R>
where
    F: FrameSource,
    B: PageTableMemory,
    T: TlbInvalidator,
    Z: FrameScrubber,
{
    pub fn protect_range(
        &mut self,
        range: VaRange,
        prot: Protection,
    ) -> Result<ProtectReport, E4Error> {
        self.ensure_live()?;
        if !self.regions.covered(range) {
            return Err(RegionError::Gap.into());
        }
        for r in self.regions.overlapping(range) {
            self.policy.validate_protection_change(r, prot)?;
        }
        // F3 can only change 4 KiB leaves; a huge leaf would need a split.
        for rec in self.vm.mappings().filter(|r| r.huge) {
            if VaRange::new(rec.virtual_address, HUGE_2M)?.overlaps(range) {
                return Err(E4Error::HugeBoundary);
            }
        }
        region_ops::check_split_budget(&self.regions, range, &self.ids)?;
        let half = range.half();
        let new_perms = prot.to_perms(half)?;

        let mut changed = 0u64;
        let mut failure = None;
        for va in range.pages_iter() {
            if self.vm.translate(va).is_err() {
                continue; // untouched demand page: the region protection applies later
            }
            match page_table::protect_page(&mut self.vm, va, new_perms) {
                Ok(_) => changed += 1,
                Err(e) => {
                    failure = Some(E4Error::Vm(e));
                    break;
                }
            }
        }
        if let Some(error) = failure {
            self.rollback_protection(range, changed);
            return Err(error);
        }
        let regions_changed =
            region_ops::set_protection(&mut self.regions, range, prot, &mut self.ids)?;
        Ok(ProtectReport {
            pages_changed: changed,
            regions_changed,
        })
    }

    /// Restores the first `count` mapped pages of `range` to their region protection.
    fn rollback_protection(&mut self, range: VaRange, count: u64) {
        let mut restored = 0u64;
        for va in range.pages_iter() {
            if restored == count {
                break;
            }
            if self.vm.translate(va).is_err() {
                continue;
            }
            let old = self.regions.find(va).map(|r| r.prot);
            let ok = old
                .and_then(|p| p.to_perms(range.half()).ok())
                .is_some_and(|perms| page_table::protect_page(&mut self.vm, va, perms).is_ok());
            if !ok {
                self.mark_degraded();
            }
            restored += 1;
        }
    }
}
