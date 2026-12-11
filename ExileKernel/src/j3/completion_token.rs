use super::{identity::CompletionOwner, types::DeliveryId};

/// Non-clonable proof authorizing one deferred completion attempt.
#[derive(Debug, PartialEq, Eq)]
pub struct CompletionToken {
    pub(super) tag: u32,
    pub(super) id: DeliveryId,
    pub(super) owner: CompletionOwner,
}
impl CompletionToken {
    pub const fn id(&self) -> DeliveryId {
        self.id
    }
    pub const fn owner(&self) -> CompletionOwner {
        self.owner
    }
}
