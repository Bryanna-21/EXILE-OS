use super::{
    identity::{CompletionOwner, DeliveryIdentity},
    types::{DeliveryId, DeliveryState, DispatchOutcome},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DeliveryRecord {
    pub(super) identity: DeliveryIdentity,
    pub(super) owner: CompletionOwner,
    pub(super) state: DeliveryState,
    pub(super) admitted_at: u64,
    pub(super) deadline: u64,
    pub(super) outcome: Option<DispatchOutcome>,
    pub(super) queue_slot: Option<u16>,
    pub(super) in_flight_counted: bool,
    pub(super) dispatch_started: bool,
}
impl DeliveryRecord {
    pub const fn id(&self) -> DeliveryId {
        self.identity.id
    }
}
