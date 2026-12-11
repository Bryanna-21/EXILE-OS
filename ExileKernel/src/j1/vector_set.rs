use super::{
    MAX_VECTORS_PER_REQUEST,
    error::{J1Error, Result},
};
use crate::g3::interrupt::VectorLease;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorSet {
    pub(super) slots: [Option<VectorLease>; MAX_VECTORS_PER_REQUEST],
    len: u8,
}
impl VectorSet {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_VECTORS_PER_REQUEST],
            len: 0,
        }
    }
    pub const fn len(&self) -> usize {
        self.len as usize
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn push(&mut self, lease: VectorLease) -> Result<()> {
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or(J1Error::Capacity)?;
        *slot = Some(lease);
        self.len = self.len.checked_add(1).ok_or(J1Error::Capacity)?;
        Ok(())
    }
    pub fn remove_index(&mut self, index: usize) -> Option<VectorLease> {
        let slot = self.slots.get_mut(index)?;
        let value = slot.take();
        if value.is_some() {
            self.len = self.len.saturating_sub(1);
        }
        value
    }
    pub fn iter(&self) -> impl Iterator<Item = VectorLease> + '_ {
        self.slots.iter().flatten().copied()
    }
}
