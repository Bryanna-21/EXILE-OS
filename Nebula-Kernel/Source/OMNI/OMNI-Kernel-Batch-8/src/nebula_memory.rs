//! Checked adapter from OMNI Batch 8's bitmap allocator to the shared Nebula frame contract.
//!
//! This adapter does not widen the allocator's physical range or claim SMP safety. The
//! underlying allocator remains limited to its documented first-1-GiB pool and requires
//! caller serialization.
//! SPDX-License-Identifier: Apache-2.0

use crate::{
    frames::{FrameAllocator, FrameError},
    nebula_memory_contract::{FrameAddr, FrameProvider, MemoryError},
};

pub struct OmniFrameProvider<'a> {
    allocator: &'a mut FrameAllocator,
}

impl<'a> OmniFrameProvider<'a> {
    pub fn new(allocator: &'a mut FrameAllocator) -> Self {
        Self { allocator }
    }
}

fn map_error(error: FrameError) -> MemoryError {
    match error {
        FrameError::OutOfRange => MemoryError::AddressOutOfRange,
        FrameError::Misaligned => MemoryError::Misaligned,
        FrameError::NotAllocated => MemoryError::NotAllocated,
    }
}

impl FrameProvider for OmniFrameProvider<'_> {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        let frame = self.allocator.alloc().ok_or(MemoryError::OutOfFrames)?;
        match FrameAddr::new(frame) {
            Ok(address) => Ok(address),
            Err(error) => {
                // Do not leak a frame if the shared contract rejects the backend result.
                let _ = self.allocator.free(frame);
                Err(error)
            }
        }
    }

    fn release_frame(&mut self, frame: PhysAddr) -> Result<(), MemoryError> {
        self.allocator.free(frame.get()).map_err(map_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nebula_memory_contract::FrameProvider;

    #[test]
    fn shared_provider_preserves_allocator_ownership_and_accounting() {
        let mut allocator = FrameAllocator::new();
        allocator.add_range(0x20_0000, 0x20_4000);
        let before = allocator.free_frames();
        {
            let mut provider = OmniFrameProvider::new(&mut allocator);
            let frame = provider.allocate_frame().unwrap();
            assert_eq!(provider.release_frame(frame), Ok(()));
            assert_eq!(provider.release_frame(frame), Err(MemoryError::NotAllocated));
        }
        assert_eq!(allocator.free_frames(), before);
    }

    #[test]
    fn shared_provider_reports_exhaustion_without_fabricating_frames() {
        let mut allocator = FrameAllocator::new();
        let mut provider = OmniFrameProvider::new(&mut allocator);
        assert_eq!(provider.allocate_frame(), Err(MemoryError::OutOfFrames));
    }
}
