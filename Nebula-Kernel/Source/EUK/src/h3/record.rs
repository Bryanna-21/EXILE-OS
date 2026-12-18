use crate::h2::{handle::H2FrameHandle, owner::FrameOwner};
use super::{priority::Priority, state::LifecycleState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationId { pub(crate) slot: usize, pub(crate) generation: u32 }
impl AllocationId {
    pub const fn slot(self) -> usize { self.slot }
    pub const fn generation(self) -> u32 { self.generation }
}

pub struct AllocationRecord {
    pub(crate) handle: Option<H2FrameHandle>,
    pub(crate) owner: FrameOwner,
    pub(crate) generation: u32,
    pub(crate) pages: u64,
    pub(crate) priority: Priority,
    pub(crate) reclaimable: bool,
    pub(crate) references: u32,
    pub(crate) pins: u32,
    pub(crate) state: LifecycleState,
    pub(crate) transaction: Option<u64>,
    pub(crate) attempts: u8,
    pub(crate) last_error: Option<super::error::H3Error>,
}
impl AllocationRecord {
    pub fn physical(&self) -> Option<u64> { self.handle.as_ref().map(|h| h.physical()) }
    pub const fn pages(&self) -> u64 { self.pages }
    pub const fn owner(&self) -> FrameOwner { self.owner }
    pub const fn state(&self) -> LifecycleState { self.state }
    pub const fn references(&self) -> u32 { self.references }
    pub const fn pins(&self) -> u32 { self.pins }
}
