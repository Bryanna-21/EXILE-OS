use super::{
    generation::SlotGeneration,
    identity::BindingOwner,
    lifecycle::BindingState,
    types::{BindingId, VectorList},
};
use crate::irq::{Handler, Owner};
#[derive(Clone, Copy)]
pub struct BindingRecord {
    pub(super) owner: BindingOwner,
    pub(super) vectors: VectorList,
    pub(super) remaining: u32,
    pub(super) state: BindingState,
    pub(super) irq_owner: Owner,
    pub(super) handler: Handler,
    pub(super) cookie: usize,
    pub(super) obligation_held: bool,
    pub(super) last_error: Option<super::error::J2Error>,
    pub(super) primary_error: Option<super::error::J2Error>,
}
#[derive(Clone, Copy)]
pub struct Slot {
    pub(super) generation: SlotGeneration,
    pub(super) record: Option<BindingRecord>,
}
impl Slot {
    pub const fn new() -> Self {
        Self {
            generation: SlotGeneration::new(),
            record: None,
        }
    }
}
impl BindingRecord {
    pub const fn id(&self) -> BindingId {
        self.owner.binding
    }
    pub const fn state(&self) -> BindingState {
        self.state
    }
    pub const fn vector_count(&self) -> usize {
        self.vectors.len()
    }
    pub const fn remaining_mask(&self) -> u32 {
        self.remaining
    }
    pub const fn last_error(&self) -> Option<super::error::J2Error> {
        self.last_error
    }
    pub const fn primary_error(&self) -> Option<super::error::J2Error> {
        self.primary_error
    }
}
