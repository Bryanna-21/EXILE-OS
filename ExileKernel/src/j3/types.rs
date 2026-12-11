use super::generation::Generation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryId {
    slot: u16,
    generation: u32,
}
impl DeliveryId {
    pub const fn new(slot: u16, generation: u32) -> Self {
        Self { slot, generation }
    }
    pub const fn slot(self) -> u16 {
        self.slot
    }
    pub const fn generation(self) -> u32 {
        self.generation
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryState {
    Created,
    Validated,
    Admitted,
    Dispatching,
    AwaitingAcknowledgement,
    Deferred,
    Completing,
    Completed,
    Cancelled,
    Failed,
    RecoveryRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchOutcome {
    Handled,
    Unhandled,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DeliveryHandle {
    pub(super) tag: u32,
    pub(super) id: DeliveryId,
}
impl DeliveryHandle {
    pub const fn id(&self) -> DeliveryId {
        self.id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) generation: Generation,
    pub(super) record: Option<super::delivery::DeliveryRecord>,
}
impl Slot {
    pub const fn new() -> Self {
        Self {
            generation: Generation::new(),
            record: None,
        }
    }
}
