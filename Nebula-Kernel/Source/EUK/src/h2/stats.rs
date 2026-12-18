//! H2 snapshot combines authoritative H1 accounting with bounded ownership metadata.
use crate::frame_alloc::FrameStats;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OwnershipStats {
    pub live_allocations: usize,
    pub live_leases: usize,
    pub shared_allocations: usize,
    pub pinned_allocations: usize,
    pub pending_release_allocations: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct H2Stats { pub frames: FrameStats, pub ownership: OwnershipStats }
