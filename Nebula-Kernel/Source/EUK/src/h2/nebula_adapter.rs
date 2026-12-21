//! Checked adapter from H2's lease-based ownership to the shared Nebula frame contract.
//!
//! The adapter retains the non-cloneable H2 lease for every frame it exposes. A physical
//! address is only a lookup key; release authority remains the stored H2FrameHandle.
//! SPDX-License-Identifier: Apache-2.0

use super::{
    constraints::AllocationConstraints,
    error::H2Error,
    handle::H2FrameHandle,
    owner::FrameOwner,
    nebula_memory_contract::{FrameAddr, FrameProvider, MemoryError},
    ownership::H2Memory,
};
use crate::frame_alloc::FrameError;

fn map_error(error: H2Error) -> MemoryError {
    match error {
        H2Error::OutOfMemory | H2Error::MetadataExhausted => MemoryError::OutOfFrames,
        H2Error::OwnershipMismatch => MemoryError::OwnershipMismatch,
        H2Error::Allocator(FrameError::UnknownAllocation) => MemoryError::NotAllocated,
        H2Error::Allocator(FrameError::InvalidAlignment) => MemoryError::Misaligned,
        H2Error::Allocator(FrameError::InvalidRange) => MemoryError::AddressOutOfRange,
        H2Error::Allocator(FrameError::Overflow) => MemoryError::AddressOverflow,
        H2Error::Allocator(FrameError::OutOfMemory | FrameError::Capacity) => {
            MemoryError::OutOfFrames
        },
        _ => MemoryError::BackendUnavailable,
    }
}

/// Frame-provider view over H2. Each successful allocation occupies one lease slot until
/// the matching physical frame is released. Exhausting lease metadata fails closed.
pub struct H2FrameProvider<'m, 'a, const R: usize, const A: usize, const N: usize, const L: usize> {
    memory: &'m mut H2Memory<'a, R, A, N>,
    owner: FrameOwner,
    leases: [Option<H2FrameHandle>; L],
}

impl<'m, 'a, const R: usize, const A: usize, const N: usize, const L: usize>
    H2FrameProvider<'m, 'a, R, A, N, L>
{
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>, owner: FrameOwner) -> Self {
        Self {
            memory,
            owner,
            leases: core::array::from_fn(|_| None),
        }
    }

    pub fn live_leases(&self) -> usize {
        self.leases.iter().filter(|lease| lease.is_some()).count()
    }
}

impl<const R: usize, const A: usize, const N: usize, const L: usize> FrameProvider
    for H2FrameProvider<'_, '_, R, A, N, L>
{
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        let slot = self
            .leases
            .iter()
            .position(Option::is_none)
            .ok_or(MemoryError::OutOfFrames)?;
        let handle = self
            .memory
            .allocate(self.owner, AllocationConstraints::new(1))
            .map_err(map_error)?;
        let address = match FrameAddr::new(handle.physical()) {
            Ok(address) => address,
            Err(error) => {
                let mut handle = handle;
                let _ = self.memory.release(&mut handle);
                return Err(error);
            }
        };
        self.leases[slot] = Some(handle);
        Ok(address)
    }

    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        let slot = self
            .leases
            .iter()
            .position(|lease| {
                lease
                    .as_ref()
                    .is_some_and(|handle| handle.physical() == frame.get())
            })
            .ok_or(MemoryError::NotAllocated)?;
        let mut handle = self.leases[slot].take().ok_or(MemoryError::NotAllocated)?;
        match self.memory.release(&mut handle) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.leases[slot] = Some(handle);
                Err(map_error(error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};

    fn allocator() -> FrameAllocator<8, 32> {
        let mut allocator = FrameAllocator::new();
        allocator.add_range(FrameRange::new(0x20_0000, 32).unwrap()).unwrap();
        allocator
    }

    #[test]
    fn shared_provider_retains_h2_lease_until_release() {
        let mut allocator = allocator();
        let before = allocator.free_pages();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut provider =
                H2FrameProvider::<8, 32, 16, 8>::new(&mut memory, FrameOwner::PageTable);
            let frame = provider.allocate_frame().unwrap();
            assert_eq!(provider.live_leases(), 1);
            assert_eq!(provider.release_frame(frame), Ok(()));
            assert_eq!(provider.live_leases(), 0);
            assert_eq!(provider.release_frame(frame), Err(MemoryError::NotAllocated));
        }
        memory.audit().unwrap();
        memory.shutdown().unwrap();
        assert_eq!(allocator.free_pages(), before);
    }

    #[test]
    fn provider_metadata_exhaustion_does_not_leak_a_frame() {
        let mut allocator = allocator();
        let before = allocator.free_pages();
        let mut memory = H2Memory::<8, 32, 16>::new(&mut allocator);
        {
            let mut provider =
                H2FrameProvider::<8, 32, 16, 1>::new(&mut memory, FrameOwner::Process(9));
            let frame = provider.allocate_frame().unwrap();
            assert_eq!(provider.allocate_frame(), Err(MemoryError::OutOfFrames));
            assert_eq!(provider.live_leases(), 1);
            assert_eq!(provider.release_frame(frame), Ok(()));
            assert_eq!(provider.live_leases(), 0);
        }
        memory.audit().unwrap();
        memory.shutdown().unwrap();
        assert_eq!(allocator.free_pages(), before);
    }
}
