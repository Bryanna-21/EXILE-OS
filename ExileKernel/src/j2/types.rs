use crate::{
    e2::device_id::DeviceId,
    g3::interrupt::VectorLease,
    j1::{generation::InterruptId, identity::HolderId},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingId {
    slot: u16,
    generation: u32,
}
impl BindingId {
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
pub struct BindingIdentity {
    pub id: BindingId,
    pub lease_registry_tag: u32,
    pub lease: InterruptId,
    pub device: DeviceId,
    pub holder: HolderId,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorList {
    values: [Option<VectorLease>; crate::j1::MAX_VECTORS_PER_REQUEST],
    len: u8,
}
impl VectorList {
    pub const fn empty() -> Self {
        Self {
            values: [None; crate::j1::MAX_VECTORS_PER_REQUEST],
            len: 0,
        }
    }
    pub fn push(&mut self, v: VectorLease) -> bool {
        if self.len as usize >= self.values.len() {
            return false;
        }
        self.values[self.len as usize] = Some(v);
        self.len += 1;
        true
    }
    pub const fn len(&self) -> usize {
        self.len as usize
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn get(&self, i: usize) -> Option<VectorLease> {
        if i < self.len() {
            self.values[i]
        } else {
            None
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = VectorLease> + '_ {
        self.values[..self.len()].iter().flatten().copied()
    }
}
