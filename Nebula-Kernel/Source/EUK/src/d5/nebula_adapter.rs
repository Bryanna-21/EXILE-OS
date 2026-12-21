//! Adapters from EUK D5's checked memory traits to the source-shared Nebula contract.
//! The D5 backend remains authoritative for address-space mapping and rollback.
//! SPDX-License-Identifier: Apache-2.0

use crate::{
    address_space::{FrameAlloc, FrameError, MemError, PhysMem},
    nebula_memory_contract::{FrameAddr, FrameProvider, MemoryError, PhysAddr, PhysicalMemory},
};

pub struct D5FrameProvider<'a, A: FrameAlloc> {
    allocator: &'a mut A,
}

impl<'a, A: FrameAlloc> D5FrameProvider<'a, A> {
    pub fn new(allocator: &'a mut A) -> Self { Self { allocator } }
}

fn map_frame_error(error: FrameError) -> MemoryError {
    match error {
        FrameError::NotAllocated => MemoryError::NotAllocated,
        FrameError::Misaligned => MemoryError::Misaligned,
        FrameError::OutOfRange => MemoryError::AddressOutOfRange,
    }
}

impl<A: FrameAlloc> FrameProvider for D5FrameProvider<'_, A> {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        let frame = self.allocator.alloc_frame().ok_or(MemoryError::OutOfFrames)?;
        match FrameAddr::new(frame) {
            Ok(frame) => Ok(frame),
            Err(error) => {
                let _ = self.allocator.free_frame(frame);
                Err(error)
            }
        }
    }

    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        self.allocator.free_frame(frame.get()).map_err(map_frame_error)
    }
}

pub struct D5PhysicalMemory<'a, M: PhysMem> {
    memory: &'a mut M,
}

impl<'a, M: PhysMem> D5PhysicalMemory<'a, M> {
    pub fn new(memory: &'a mut M) -> Self { Self { memory } }
}

impl<M: PhysMem> PhysicalMemory for D5PhysicalMemory<'_, M> {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        self.memory.read_u64(address.get()).map_err(map_mem_error)
    }

    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError> {
        self.memory.write_u64(address.get(), value).map_err(map_mem_error)
    }

    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError> {
        self.memory.read_bytes(address.get(), output).map_err(map_mem_error)
    }

    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError> {
        self.memory.write_bytes(address.get(), input).map_err(map_mem_error)
    }

    fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        self.memory.zero_page(frame.get()).map_err(map_mem_error)
    }
}

fn map_mem_error(_: MemError) -> MemoryError {
    MemoryError::PhysicalAccessFailed
}
