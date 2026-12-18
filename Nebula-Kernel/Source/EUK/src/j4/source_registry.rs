use crate::j4::{
    errors::{J4Error, Result},
    generation::Slot,
    identity::Key,
    source::SourceRecord,
};
#[derive(Debug, PartialEq, Eq)]
pub struct SourceHandle {
    pub(super) tag: u32,
    pub(super) key: Key,
}
impl SourceHandle {
    pub const fn key(&self) -> Key {
        self.key
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) struct SourceSlot {
    pub generation: Slot,
    pub record: Option<SourceRecord>,
}
impl SourceSlot {
    pub const fn new() -> Self {
        Self {
            generation: Slot::new(),
            record: None,
        }
    }
}
pub(super) fn locate<const N: usize>(
    slots: &[SourceSlot; N],
    tag: u32,
    h: &SourceHandle,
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
