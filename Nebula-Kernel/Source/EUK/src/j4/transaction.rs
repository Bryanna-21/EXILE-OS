use crate::j4::{identity::Key, route::RouteRecord, transaction_state::TransactionState};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransactionRecord {
    pub route_slot: u16,
    pub route_generation: u32,
    pub source: Key,
    pub controller: Key,
    pub state: TransactionState,
    pub route: RouteRecord,
}
#[derive(Debug, PartialEq, Eq)]
pub struct TransactionHandle {
    pub(super) tag: u32,
    pub(super) key: Key,
}
impl TransactionHandle {
    pub const fn key(&self) -> Key {
        self.key
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) struct TransactionSlot {
    pub generation: crate::j4::generation::Slot,
    pub record: Option<TransactionRecord>,
}
impl TransactionSlot {
    pub const fn new() -> Self {
        Self {
            generation: crate::j4::generation::Slot::new(),
            record: None,
        }
    }
}
