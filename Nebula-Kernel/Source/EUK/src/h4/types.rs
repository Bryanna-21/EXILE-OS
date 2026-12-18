use crate::h2::{FrameOwner, H2FrameHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    E3PageTable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLeaseIdentity {
    pub slot: usize,
    pub generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceIdentity {
    pub slot: usize,
    pub generation: u32,
    pub lease_id: u64,
    pub instance_id: u64,
    pub physical: u64,
    pub pages: u64,
    pub source: Option<SourceLeaseIdentity>,
}
impl ResourceIdentity {
    pub fn from_handle(handle: &H2FrameHandle) -> Self {
        Self {
            slot: handle.slot(),
            generation: handle.generation(),
            lease_id: handle.lease_id(),
            instance_id: handle.instance_id(),
            physical: handle.physical(),
            pages: handle.pages(),
            source: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceId {
    pub slot: usize,
    pub generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransactionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceSnapshot {
    pub id: ResourceId,
    pub identity: ResourceIdentity,
    pub owner: FrameOwner,
    pub kind: ResourceKind,
    pub lifecycle: super::lifecycle::Lifecycle,
    pub references: u32,
    pub pins: u32,
}
