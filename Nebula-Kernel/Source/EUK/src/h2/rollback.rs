//! Explicit multi-frame rollback. Failed releases retain their handles for recovery.
use super::{
    constraints::AllocationConstraints,
    error::H2Error,
    handle::H2FrameHandle,
    owner::FrameOwner,
    ownership::H2Memory,
};

#[derive(Debug, PartialEq, Eq)]
pub struct RollbackFailure<const B: usize> {
    pub allocation_error: H2Error,
    pub rollback_error: Option<H2Error>,
    /// Handles whose rollback release failed. The caller must retain and retry them.
    pub remaining: [Option<H2FrameHandle>; B],
}

pub fn allocate_batch<
    const R: usize, const A: usize, const N: usize, const B: usize,
>(
    memory: &mut H2Memory<'_, R, A, N>,
    owner: FrameOwner,
    pages_per_item: u64,
) -> Result<[Option<H2FrameHandle>; B], RollbackFailure<B>> {
    let mut batch: [Option<H2FrameHandle>; B] = core::array::from_fn(|_| None);

    for i in 0..B {
        match memory.allocate(owner, AllocationConstraints::new(pages_per_item)) {
            Ok(handle) => batch[i] = Some(handle),
            Err(allocation_error) => {
                let mut rollback_error = None;
                for item in &mut batch {
                    if let Some(handle) = item.as_mut() {
                        if let Err(error) = memory.release(handle) {
                            if rollback_error.is_none() {
                                rollback_error = Some(error);
                            }
                        } else {
                            *item = None;
                        }
                    }
                }
                return Err(RollbackFailure {
                    allocation_error,
                    rollback_error,
                    remaining: batch,
                });
            }
        }
    }
    Ok(batch)
}

pub fn release_batch<
    const R: usize, const A: usize, const N: usize, const B: usize,
>(
    memory: &mut H2Memory<'_, R, A, N>,
    batch: &mut [Option<H2FrameHandle>; B],
) -> Result<(), H2Error> {
    for item in batch.iter_mut() {
        if let Some(handle) = item.as_mut() {
            memory.release(handle)?;
            *item = None;
        }
    }
    Ok(())
}
