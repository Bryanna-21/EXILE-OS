//! Non-cloneable allocation lease. Physical addresses are observations, not release authority.
#[derive(Debug, PartialEq, Eq)]
pub struct H2FrameHandle {
    pub(crate) slot: usize,
    pub(crate) generation: u32,
    pub(crate) lease_id: u64,
    pub(crate) instance_id: u64,
    pub(crate) physical: u64,
    pub(crate) pages: u64,
    pub(crate) active: bool,
}
impl H2FrameHandle {
    pub const fn physical(&self) -> u64 {
        self.physical
    }
    pub const fn pages(&self) -> u64 {
        self.pages
    }
    pub const fn generation(&self) -> u32 {
        self.generation
    }
    pub const fn is_active(&self) -> bool {
        self.active
    }
    /// Stable ownership identity; physical address alone is never an identity.
    pub const fn slot(&self) -> usize {
        self.slot
    }
    pub const fn lease_id(&self) -> u64 {
        self.lease_id
    }
    pub const fn instance_id(&self) -> u64 {
        self.instance_id
    }
}
