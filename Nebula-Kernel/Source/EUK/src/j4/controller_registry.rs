use crate::j4::{
    controller::ControllerRecord,
    errors::{J4Error, Result},
    generation::Slot,
    identity::Key,
};
#[derive(Debug, PartialEq, Eq)]
pub struct ControllerHandle {
    pub(super) tag: u32,
    pub(super) key: Key,
}
impl ControllerHandle {
    pub const fn key(&self) -> Key {
        self.key
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) struct ControllerSlot {
    pub generation: Slot,
    pub record: Option<ControllerRecord>,
}
impl ControllerSlot {
    pub const fn new() -> Self {
        Self {
            generation: Slot::new(),
            record: None,
        }
    }
}
pub(super) fn locate<const N: usize>(
    slots: &[ControllerSlot; N],
    tag: u32,
    h: &ControllerHandle,
) -> Result<usize> {
    if h.tag != tag {
        return Err(J4Error::ForeignHandle);
    }
    let i = h.key.slot() as usize;
    let s = slots.get(i).ok_or(J4Error::StaleHandle)?;
    if s.generation.retired
        || s.generation.generation.get() != h.key.generation()
        || s.record.is_none()
    {
        return Err(J4Error::StaleHandle);
    }
    Ok(i)
}
