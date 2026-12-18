//! Bounded metadata records; no heap allocation or recursive allocator use.
use crate::frame_alloc::FrameToken;
use super::owner::FrameOwner;

#[derive(Debug, Clone, Copy)]
pub(crate) struct AllocationRecord {
    pub token: FrameToken,
    pub owner: FrameOwner,
    pub references: u32,
    pub pins: u32,
    pub pending_release: bool,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct LeaseRecord {
    pub allocation_slot: usize,
    pub generation: u32,
    pub lease_id: u64,
}
