//! H2-backed D5 frame allocator adapter.
//!
//! D5 still consumes its small `FrameAlloc` interface, but H2 remains the sole
//! physical-frame inventory and ownership authority. A failed release stays in
//! this adapter's ledger and is retried before another allocation is issued.

use crate::d5::address_space::{FrameAlloc, FrameError};
use crate::e3::vm::{
    frame_source::{FrameLease, FrameOwner, FrameSource},
    h2_frame_source::H2FrameSource,
};
use crate::h2::{H2Error, H2Memory};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum D5FrameAuditError {
    LeaseMismatch,
    DuplicatePhysical,
    H2(H2Error),
}

impl From<H2Error> for D5FrameAuditError {
    fn from(value: H2Error) -> Self {
        Self::H2(value)
    }
}

/// Adapts H2 process leases to D5's legacy physical-frame allocation interface.
pub struct D5H2FrameAlloc<
    'm,
    'a,
    const R: usize,
    const A: usize,
    const H2N: usize,
    const SLOTS: usize,
> {
    source: H2FrameSource<'m, 'a, R, A, H2N>,
    leases: [Option<FrameLease>; SLOTS],
    issued: [bool; SLOTS],
}

impl<
        'm,
        'a,
        const R: usize,
        const A: usize,
        const H2N: usize,
        const SLOTS: usize,
    > D5H2FrameAlloc<'m, 'a, R, A, H2N, SLOTS>
{
    pub fn new(memory: &'m mut H2Memory<'a, R, A, H2N>, process_id: u64) -> Self {
        Self {
            source: H2FrameSource::new(memory, FrameOwner::Process(process_id)),
            leases: [None; SLOTS],
            issued: [false; SLOTS],
        }
    }

    /// Retries leases whose D5 release previously failed.
    pub fn retry_pending_releases(&mut self) -> Result<(), FrameError> {
        for slot in 0..SLOTS {
            if self.issued[slot] {
                continue;
            }

            let Some(lease) = self.leases[slot] else {
                continue;
            };

            self.source
                .release(lease)
                .map_err(|_| FrameError::NotAllocated)?;
            self.leases[slot] = None;
        }

        Ok(())
    }

    pub fn audit(&self, expected_process: u64) -> Result<(), D5FrameAuditError> {
        let mut count = 0usize;
        let mut issued = 0usize;

        for slot in 0..SLOTS {
            let Some(lease) = self.leases[slot] else {
                if self.issued[slot] {
                    return Err(D5FrameAuditError::LeaseMismatch);
                }
                continue;
            };

            count += 1;
            if self.issued[slot] {
                issued += 1;
            }
            if lease.owner() != FrameOwner::Process(expected_process) {
                return Err(D5FrameAuditError::LeaseMismatch);
            }

            for other in (slot + 1)..SLOTS {
                if self.leases[other].is_some_and(|candidate| {
                    candidate.physical() == lease.physical()
                }) {
                    return Err(D5FrameAuditError::DuplicatePhysical);
                }
            }
        }

        if self.source.live() != count || issued > count {
            return Err(D5FrameAuditError::LeaseMismatch);
        }

        self.source.audit()?;
        Ok(())
    }
}

impl<
        'm,
        'a,
        const R: usize,
        const A: usize,
        const H2N: usize,
        const SLOTS: usize,
    > FrameAlloc for D5H2FrameAlloc<'m, 'a, R, A, H2N, SLOTS>
{
    fn alloc_frame(&mut self) -> Option<u64> {
        self.retry_pending_releases().ok()?;
        let slot = self.leases.iter().position(Option::is_none)?;
        let lease = self.source.allocate().ok()?;
        let physical = lease.physical();

        self.leases[slot] = Some(lease);
        self.issued[slot] = true;
        Some(physical)
    }

    fn free_frame(&mut self, physical: u64) -> Result<(), FrameError> {
        let slot = self
            .leases
            .iter()
            .position(|lease| lease.is_some_and(|lease| lease.physical() == physical))
            .ok_or(FrameError::NotAllocated)?;

        if !self.issued[slot] {
            return Err(FrameError::NotAllocated);
        }

        let lease = self.leases[slot].ok_or(FrameError::NotAllocated)?;
        self.issued[slot] = false;

        if self.source.release(lease).is_ok() {
            self.leases[slot] = None;
            Ok(())
        } else {
            // Keep the ownership record. The next allocation retries this release.
            self.leases[slot] = Some(lease);
            Err(FrameError::NotAllocated)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::h1::frame_alloc::FrameAllocator;

    fn allocator<const N: usize>() -> FrameAllocator<N> {
        let mut allocator = FrameAllocator::new();
        allocator.add_region(0x20_0000, N as u64).unwrap();
        allocator
    }

    #[test]
    fn d5_adapter_retries_a_retained_h2_lease_before_reuse() {
        let mut allocator = allocator::<32>();
        let mut memory = H2Memory::<8, 32, 64>::new(&mut allocator);
        {
            let mut frames = D5H2FrameAlloc::<8, 32, 64, 8>::new(&mut memory, 13);
            let first = frames.alloc_frame().unwrap();
            let second = frames.alloc_frame().unwrap();
            assert_ne!(first, second);
            frames.audit(13).unwrap();

            // Model a lease retained after a prior release failure.
            frames.issued[0] = false;
            frames.retry_pending_releases().unwrap();
            assert!(frames.leases[0].is_none());
            frames.audit(13).unwrap();

            frames.free_frame(second).unwrap();
            frames.retry_pending_releases().unwrap();
            frames.audit(13).unwrap();
        }
        memory.audit().unwrap();
        memory.shutdown().unwrap();
    }

    #[test]
    fn d5_adapter_detects_unissued_h2_leases() {
        let mut allocator = allocator::<16>();
        let mut memory = H2Memory::<8, 16, 32>::new(&mut allocator);
        {
            let mut frames = D5H2FrameAlloc::<8, 16, 32, 4>::new(&mut memory, 17);
            let unissued = frames.source.allocate().unwrap();
            assert_eq!(frames.audit(17), Err(D5FrameAuditError::LeaseMismatch));
            frames.source.release(unissued).unwrap();
        }
        memory.audit().unwrap();
        memory.shutdown().unwrap();
    }
}
