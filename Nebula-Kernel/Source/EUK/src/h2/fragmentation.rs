//! Allocation-free fragmentation summary over H1's sorted free-range inventory.
use crate::frame_alloc::FrameAllocator;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Fragmentation { pub free_ranges: usize, pub free_pages: u64, pub largest_run_pages: u64 }
pub fn measure<const R: usize, const A: usize>(a: &FrameAllocator<R, A>) -> Fragmentation {
    let mut out = Fragmentation::default();
    for r in a.free_ranges() { out.free_ranges += 1; out.free_pages = out.free_pages.saturating_add(r.pages); out.largest_run_pages = out.largest_run_pages.max(r.pages); }
    out
}
