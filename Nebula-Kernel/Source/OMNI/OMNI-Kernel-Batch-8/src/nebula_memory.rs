//! Checked adapter from OMNI Batch 8's bitmap allocator to the shared Nebula frame contract.
//!
//! This adapter does not widen the allocator's physical range or claim SMP safety. The
//! underlying allocator remains limited to its documented first-1-GiB pool and requires
//! caller serialization.
//! SPDX-License-Identifier: Apache-2.0

use crate::{
    frames::{FrameAllocator, FrameError},
    nebula_memory_contract::{FrameAddr, FrameProvider, MemoryError, PhysAddr, PhysicalMemory},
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

/// Checked identity-map window for OMNI's legacy infallible PhysMem implementation.
/// Bounds must describe memory that is actually mapped and writable by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalWindow {
    start: u64,
    end: u64,
}

impl PhysicalWindow {
    pub fn new(start: u64, end: u64) -> Result<Self, MemoryError> {
        if start >= end || start % 8 != 0 || end % 8 != 0 || end > crate::paging::PHYS_LIMIT {
            return Err(MemoryError::Misaligned);
        }
        Ok(Self { start, end })
    }

    fn contains(&self, address: u64, length: u64) -> bool {
        address >= self.start
            && address.checked_add(length).is_some_and(|end| end <= self.end)
    }
}

/// Converts OMNI's infallible mapper memory interface into the shared fallible contract.
/// The explicit window is mandatory: this adapter never treats an arbitrary physical address
/// as safe merely because the legacy trait accepts a u64.
pub struct OmniPhysicalMemory<'a, M: crate::paging::PhysMem> {
    memory: &'a mut M,
    window: PhysicalWindow,
}

impl<'a, M: crate::paging::PhysMem> OmniPhysicalMemory<'a, M> {
    pub fn new(memory: &'a mut M, window: PhysicalWindow) -> Self {
        Self { memory, window }
    }

    fn checked_word(&self, address: u64) -> Result<u64, MemoryError> {
        if address % 8 != 0 || !self.window.contains(address, 8) {
            return Err(MemoryError::PhysicalAccessFailed);
        }
        Ok(address)
    }
}

impl<M: crate::paging::PhysMem> PhysicalMemory for OmniPhysicalMemory<'_, M> {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        let address = self.checked_word(address.get())?;
        Ok(self.memory.read_u64(address))
    }

    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError> {
        let address = self.checked_word(address.get())?;
        self.memory.write_u64(address, value);
        Ok(())
    }

    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError> {
        let start = address.get();
        if !self.window.contains(start, output.len() as u64) {
            return Err(MemoryError::PhysicalAccessFailed);
        }
        for (index, byte) in output.iter_mut().enumerate() {
            let current = start + index as u64;
            let word_address = current & !7;
            let word_address = self.checked_word(word_address)?;
            let word = self.memory.read_u64(word_address);
            *byte = ((word >> ((current & 7) * 8)) & 0xff) as u8;
        }
        Ok(())
    }

    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError> {
        let start = address.get();
        if !self.window.contains(start, input.len() as u64) {
            return Err(MemoryError::PhysicalAccessFailed);
        }
        for (index, byte) in input.iter().enumerate() {
            let current = start + index as u64;
            let word_address = current & !7;
            let word_address = self.checked_word(word_address)?;
            let shift = (current & 7) * 8;
            let old = self.memory.read_u64(word_address);
            let updated = (old & !(0xffu64 << shift)) | ((*byte as u64) << shift);
            self.memory.write_u64(word_address, updated);
        }
        Ok(())
    }

    fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        if !self.window.contains(frame.get(), crate::paging::PAGE_SIZE) {
            return Err(MemoryError::PhysicalAccessFailed);
        }
        self.memory.zero_frame(frame.get());
        Ok(())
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
