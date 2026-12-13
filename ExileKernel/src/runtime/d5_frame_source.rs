//! H2-backed frame ownership adapter for the legacy D5 process address-space API.
//!
//! D5's historical FrameAlloc interface exposes physical addresses rather than leases.
//! This adapter keeps the corresponding H2 FrameLease privately, so a caller can free
//! only a frame allocated by this exact process source. H1 remains the sole allocator.
//!
//! This adapter does not make D5 page-table access safe by itself: the PhysMem backend
//! must still translate only through a validated mapping, and D5 activation remains
//! subject to the kernel-half and TLB safety prerequisites.

use crate::{
    d5_address_space::{FrameAlloc, FrameError},
    e3::vm::{
        frame_source::{FrameLease, FrameSource, FrameSourceError},
        h2_frame_source::H2FrameSource,
    },
    h2::{FrameOwner, H2Memory},
};

const PAGE_BYTES: u64 = 4096;

/// D5's address-only allocation interface backed by generation-checked H2 leases.
///
/// A lease is retained until the matching physical address is returned through
/// free_frame. Failed releases leave the slot occupied so the caller can retry.
pub struct D5H2FrameAlloc<
    'm,
    'a,
    const R: usize,
    const A: usize,
    const N: usize,
    const SLOTS: usize,
> {
    process_id: u64,
    source: H2FrameSource<'m, 'a, R, A, N, SLOTS>,
    leases: [Option<FrameLease>; SLOTS],
    issued: [bool; SLOTS],
}

impl<'m, 'a, const R: usize, const A: usize, const N: usize, const SLOTS: usize>
    D5H2FrameAlloc<'m, 'a, R, A, N, SLOTS>
{
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>, process_id: u64) -> Self {
        Self {
            process_id,
            source: H2FrameSource::new(memory, FrameOwner::Process(process_id)),
            leases: [None; SLOTS],
            issued: [false; SLOTS],
        }
    }

    pub const fn process_id(&self) -> u64 {
        self.process_id
    }

    pub fn live(&self) -> usize {
        self.leases.iter().flatten().count()
    }

    pub fn pending_release_count(&self) -> usize {
        self.leases
            .iter()
            .zip(self.issued.iter())
            .filter(|(lease, issued)| lease.is_some() && !**issued)
            .count()
    }

    /// Retries leases that could not be returned through D5's address-only API.
    /// A failed H2 release leaves the lease recorded and available for another retry.
    pub fn retry_pending_releases(&mut self) -> Result<usize, FrameError> {
        let mut released = 0;
        for slot in 0..SLOTS {
            if self.leases[slot].is_some() && !self.issued[slot] {
                if !self.issued[slot] {
            return Err(FrameError::NotAllocated);
        }
        let lease = self.leases[slot].ok_or(FrameError::NotAllocated)?;
                self.source
                    .release(lease)
                    .map_err(Self::map_source_error)?;
                self.leases[slot] = None;
                self.issued[slot] = false;
                released += 1;
            }
        }
        Ok(released)
    }

    /// Verifies the local lease ledger and the complete H2 ownership table.
    pub fn audit(&self, expected_process: u64) -> Result<(), D5FrameAuditError> {
        if self.process_id != expected_process
            || self.source.owner() != FrameOwner::Process(expected_process)
            || self.source.live() != self.live()
        {
            return Err(D5FrameAuditError::OwnerOrLedgerMismatch);
        }
        self.source.memory().audit().map_err(D5FrameAuditError::H2)
    }

    fn map_source_error(_: FrameSourceError) -> FrameError {
        // D5's legacy API cannot represent H2 ownership/capacity failures. Fail closed
        // with its generic allocation error; never fabricate a successful free.
        FrameError::NotAllocated
    }
}

impl<const R: usize, const A: usize, const N: usize, const SLOTS: usize> FrameAlloc
    for D5H2FrameAlloc<'_, '_, R, A, N, SLOTS>
{
    fn alloc_frame(&mut self) -> Option<u64> {
        let _ = self.retry_pending_releases();
        let slot = self.leases.iter().position(Option::is_none)?;
        let lease = self.source.allocate().ok()?;
        let physical = lease.physical();
        self.leases[slot] = Some(lease);
        if physical == 0 || physical & (PAGE_BYTES - 1) != 0 {
            // Retain the lease as unissued until H2 confirms its release. Never
            // discard a failed release merely because D5 cannot represent it.
            self.issued[slot] = false;
            return None;
        }
        self.issued[slot] = true;
        Some(physical)
    }

    fn free_frame(&mut self, physical: u64) -> Result<(), FrameError> {
        if physical == 0 || physical & (PAGE_BYTES - 1) != 0 {
            return Err(FrameError::Misaligned);
        }
        if physical >= (1u64 << 52) {
            return Err(FrameError::OutOfRange);
        }
        let slot = self
            .leases
            .iter()
            .position(|entry| entry.is_some_and(|lease| lease.physical() == physical))
            .ok_or(FrameError::NotAllocated)?;
        let lease = self.leases[slot].ok_or(FrameError::NotAllocated)?;
        self.source
            .release(lease)
            .map_err(Self::map_source_error)?;
        self.leases[slot] = None;
        self.issued[slot] = false;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum D5FrameAuditError {
    OwnerOrLedgerMismatch,
    H2(crate::h2::H2Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};

    fn allocator() -> FrameAllocator<8, 32> {
        let mut allocator = FrameAllocator::new();
        allocator
            .add_range(FrameRange::new(0x20_0000, 16).unwrap())
            .unwrap();
        allocator
    }

    #[test]
    fn d5_frames_are_h2_owned_by_the_process_and_returned_once() {
        let mut allocator = allocator();
        let before = allocator.free_pages();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut frames = D5H2FrameAlloc::<8, 32, 16, 8>::new(&mut memory, 73);
            let first = frames.alloc_frame().unwrap();
            let second = frames.alloc_frame().unwrap();
            assert_ne!(first, second);
            assert_eq!(frames.live(), 2);
            frames.audit(73).unwrap();
            assert_eq!(
                frames.audit(74),
                Err(D5FrameAuditError::OwnerOrLedgerMismatch)
            );
            frames.free_frame(first).unwrap();
            assert_eq!(frames.free_frame(first), Err(FrameError::NotAllocated));
            frames.free_frame(second).unwrap();
            assert_eq!(frames.live(), 0);
            frames.audit(73).unwrap();
        }
        memory.shutdown().unwrap();
        assert_eq!(allocator.free_pages(), before);
    }

    #[test]
    fn d5_adapter_rejects_unowned_and_misaligned_addresses() {
        let mut allocator = allocator();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut frames = D5H2FrameAlloc::<8, 32, 16, 4>::new(&mut memory, 9);
            assert_eq!(frames.free_frame(0x20_0000), Err(FrameError::NotAllocated));
            assert_eq!(frames.free_frame(0x20_0001), Err(FrameError::Misaligned));
            let physical = frames.alloc_frame().unwrap();
            assert_eq!(frames.free_frame(physical + PAGE_BYTES), Err(FrameError::NotAllocated));
            frames.free_frame(physical).unwrap();
        }
        memory.shutdown().unwrap();
    }

    #[test]
    fn unissued_lease_is_retained_until_h2_release_succeeds() {
        let mut allocator = allocator();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut frames = D5H2FrameAlloc::<8, 32, 16, 2>::new(&mut memory, 13);
            let lease = frames.source.allocate().unwrap();
            frames.leases[0] = Some(lease);
            frames.issued[0] = false;
            assert_eq!(frames.pending_release_count(), 1);
            frames.audit(13).unwrap();
            assert_eq!(frames.retry_pending_releases().unwrap(), 1);
            assert_eq!(frames.pending_release_count(), 0);
            assert_eq!(frames.live(), 0);
            frames.audit(13).unwrap();
        }
        memory.shutdown().unwrap();
    }

    #[test]
    fn exhausted_adapter_does_not_leak_or_reuse_live_slots() {
        let mut allocator = allocator();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut frames = D5H2FrameAlloc::<8, 32, 16, 1>::new(&mut memory, 11);
            let physical = frames.alloc_frame().unwrap();
            assert_eq!(frames.alloc_frame(), None);
            assert_eq!(frames.live(), 1);
            frames.free_frame(physical).unwrap();
            let replacement = frames.alloc_frame().unwrap();
            frames.free_frame(replacement).unwrap();
        }
        // Every live H2 lease is returned before shutdown.
        memory.shutdown().unwrap();
    }
}
