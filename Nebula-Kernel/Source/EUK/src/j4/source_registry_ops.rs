use crate::j4::{
    errors::{J4Error, Result},
    identity::Key,
    source::{SourceDescriptor, SourceRecord},
    source_registry::{SourceHandle, SourceSlot},
};
pub(super) fn register<const N: usize>(
    slots: &mut [SourceSlot; N],
    tag: u32,
    d: SourceDescriptor,
) -> Result<SourceHandle> {
    if tag == 0 || d.id.0 == 0 || d.owner == 0 {
        return Err(J4Error::InvalidIdentity);
    }
    if d.kind.is_reserved() {
        return Err(J4Error::ReservedSource);
    }
    if slots
        .iter()
        .filter_map(|s| s.record)
        .any(|r| r.descriptor.id == d.id)
    {
        return Err(J4Error::DuplicateIdentity);
    }
    let i = slots
        .iter()
        .position(|s| s.record.is_none() && !s.generation.retired)
        .ok_or(J4Error::Capacity)?;
    let key = Key::new(
        u16::try_from(i).map_err(|_| J4Error::Capacity)?,
        slots[i].generation.generation.get(),
    );
    slots[i].record = Some(SourceRecord::new(d));
    Ok(SourceHandle { tag, key })
}
pub(super) fn retire<const N: usize>(
    slots: &mut [SourceSlot; N],
    tag: u32,
    h: &SourceHandle,
    caller: u32,
    has_routes: bool,
) -> Result<()> {
    let i = super::source_registry::locate(slots, tag, h)?;
    let r = slots[i].record.ok_or(J4Error::StaleHandle)?;
    if r.descriptor.owner != caller {
        return Err(J4Error::WrongOwner);
    }
    if has_routes {
        return Err(J4Error::InUse);
    }
    slots[i].record = None;
    slots[i].generation.retire();
    Ok(())
}
