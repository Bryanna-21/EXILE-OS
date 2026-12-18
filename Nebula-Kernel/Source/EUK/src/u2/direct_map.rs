//! Checked physical direct map (U2): `virt = DIRECT_MAP_BASE + phys` for usable RAM only.
//!
//! Only ranges the memory-map normalizer classified usable are mapped (inward-rounded to whole
//! pages, page 0 and anything >= `DIRECT_MAP_LIMIT` excluded). The kernel image's frames are
//! removed from the direct map so text/rodata can never be reached through a writable alias.
//! Reserved, ACPI, MMIO and unknown physical memory is never present in it.
use super::layout::{DIRECT_MAP_BASE, DIRECT_MAP_LIMIT};
use super::mapping_plan::{MappingPlan, Tag, PERMS_DATA};
use super::ranges::PAGE;
use super::Error;
use crate::range::PhysRange;

pub struct DirectMap<const N: usize> {
    cover: [Option<PhysRange>; N],
    len: usize,
}

impl<const N: usize> DirectMap<N> {
    pub const fn new() -> Self {
        Self { cover: [None; N], len: 0 }
    }
    pub fn ranges(&self) -> impl Iterator<Item = PhysRange> + '_ {
        self.cover[..self.len].iter().flatten().copied()
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds the direct-map mappings for `usable` (minus `image`) to `plan`. Returns pages.
    pub fn plan<I, const P: usize>(
        &mut self,
        plan: &mut MappingPlan<P>,
        usable: I,
        image: PhysRange,
    ) -> Result<u64, Error>
    where
        I: IntoIterator<Item = PhysRange>,
    {
        plan.deny_alias_of(image)?;
        let mut pages = 0u64;
        for r in usable {
            let Some(r) = r.shrink_to_granule(PAGE)? else { continue };
            let Some(r) = r.clip(PAGE, DIRECT_MAP_LIMIT) else { continue };
            let (a, b) = r.subtract(&image);
            for piece in [a, b].into_iter().flatten() {
                plan.add(DIRECT_MAP_BASE + piece.start(), piece.len(), piece.start(), PERMS_DATA, Tag::DirectMap)?;
                if self.len == N {
                    return Err(Error::PlanCapacity);
                }
                self.cover[self.len] = Some(piece);
                self.len += 1;
                pages += piece.len() / PAGE;
            }
        }
        if self.len == 0 {
            return Err(Error::Empty);
        }
        Ok(pages)
    }

    pub fn covers(&self, pa: u64, len: u64) -> bool {
        let Some(end) = pa.checked_add(len) else { return false };
        if len == 0 {
            return false;
        }
        self.ranges().any(|r| r.start() <= pa && end <= r.end())
    }

    /// Virtual address for `[pa, pa+len)`; the whole span must lie in one mapped range.
    pub fn phys_to_virt(&self, pa: u64, len: u64) -> Result<u64, Error> {
        if !self.covers(pa, len) {
            return Err(Error::PhysUnsafe);
        }
        Ok(DIRECT_MAP_BASE + pa)
    }

    /// Physical address for a direct-map virtual span, with the same coverage rule.
    pub fn virt_to_phys(&self, va: u64, len: u64) -> Result<u64, Error> {
        let pa = va.checked_sub(DIRECT_MAP_BASE).ok_or(Error::NotKernelHalf)?;
        if !self.covers(pa, len) {
            return Err(Error::PhysUnsafe);
        }
        Ok(pa)
    }
}

impl<const N: usize> Default for DirectMap<N> {
    fn default() -> Self {
        Self::new()
    }
}
