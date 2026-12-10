use super::{error::H4Error, owner, types::ResourceIdentity};
use crate::h2::{FrameOwner, H2FrameHandle, H2Memory};

pub fn validate_handle<const R: usize, const A: usize, const N: usize>(
    memory: &H2Memory<'_, R, A, N>,
    handle: &H2FrameHandle,
    expected: FrameOwner,
) -> Result<ResourceIdentity, H4Error> {
    if !memory.validate(handle) {
        return Err(H4Error::StaleGeneration);
    }
    let snapshot = memory
        .ownership_snapshot(handle)
        .map_err(|_| H4Error::StaleGeneration)?;
    owner::validate(&snapshot, expected)?;
    let identity = ResourceIdentity::from_handle(handle);
    if identity.slot != snapshot.slot
        || identity.generation != snapshot.generation
        || identity.lease_id != snapshot.lease_id
        || identity.instance_id != snapshot.instance_id
        || identity.physical != snapshot.physical
        || identity.pages != snapshot.pages
    {
        return Err(H4Error::InvalidIdentity);
    }
    Ok(identity)
}

pub fn validate_batch<const R: usize, const A: usize, const N: usize, const S: usize>(
    memory: &H2Memory<'_, R, A, N>,
    handles: &[Option<H2FrameHandle>; S],
    count: usize,
    expected: FrameOwner,
) -> Result<(), H4Error> {
    if handles.iter().filter(|h| h.is_some()).count() != count {
        return Err(H4Error::InvalidIdentity);
    }
    for (i, handle) in handles.iter().enumerate() {
        if let Some(handle) = handle {
            let identity = validate_handle(memory, handle, expected)?;
            if handles[..i]
                .iter()
                .flatten()
                .any(|prior| ResourceIdentity::from_handle(prior) == identity)
            {
                return Err(H4Error::DuplicateResource);
            }
        }
    }
    Ok(())
}
