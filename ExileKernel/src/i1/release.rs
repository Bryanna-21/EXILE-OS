//! Two-phase release. The record is authenticated and marked pending *before* any external
//! step runs, and is dropped only after every external step succeeded. A failure therefore
//! never discards ownership information. I1 never frees physical frames: it holds none.
use super::error::Result;
use super::registry::ResourceRegistry;
use super::reservation::ReservationHandle;
use super::resource::ResourceDescriptor;
use super::types::{HolderId, ResourceId, Sharing};

/// External state that mirrors a reservation (for example a G2 lease) and must be released
/// before the I1 record may be dropped.
pub trait ReleaseSink {
    fn release_external(
        &mut self,
        id: ResourceId,
        descriptor: &ResourceDescriptor,
        sharing: Sharing,
    ) -> Result<()>;
}

/// For callers with no external mirror.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullSink;
impl ReleaseSink for NullSink {
    fn release_external(
        &mut self,
        _: ResourceId,
        _: &ResourceDescriptor,
        _: Sharing,
    ) -> Result<()> {
        Ok(())
    }
}

/// Release `handle` on behalf of `caller`.
///
/// * wrong caller or stale/foreign handle: error, no state change;
/// * external failure: error, record stays `ReleasePending` and the same handle may retry,
///   or `recovery::recover_pending` may finish it;
/// * repeated release after success: `StaleHandle`, every time.
pub fn release<const N: usize, S: ReleaseSink>(
    registry: &mut ResourceRegistry<N>,
    sink: &mut S,
    handle: &ReservationHandle,
    caller: HolderId,
) -> Result<()> {
    let pending = registry.begin_release(handle, caller)?;
    match sink.release_external(pending.id, &pending.descriptor, pending.sharing) {
        Ok(()) => registry.finish_release(pending.id),
        Err(e) => {
            registry.note_partial_failure();
            Err(e)
        }
    }
}
