use super::{
    lifecycle::Lifecycle,
    types::{ResourceId, ResourceIdentity, ResourceKind, ResourceSnapshot},
};
use crate::h2::FrameOwner;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceRecord {
    pub id: ResourceId,
    pub identity: ResourceIdentity,
    pub owner: FrameOwner,
    pub kind: ResourceKind,
    pub lifecycle: Lifecycle,
    pub references: u32,
    pub pins: u32,
}
impl ResourceRecord {
    pub const fn snapshot(self) -> ResourceSnapshot {
        ResourceSnapshot {
            id: self.id,
            identity: self.identity,
            owner: self.owner,
            kind: self.kind,
            lifecycle: self.lifecycle,
            references: self.references,
            pins: self.pins,
        }
    }
}
