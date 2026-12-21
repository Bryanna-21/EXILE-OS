//! Adapters from EUK D5's checked memory traits to the source-shared Nebula contract.
//! The D5 backend remains authoritative for address-space mapping and rollback.
//! SPDX-License-Identifier: Apache-2.0

use crate::{
    address_space::{FrameAlloc, PhysMem},
    nebula_memory_contract::{
        AddressSpaceBackend, AddressSpaceLifecycle, FrameAddr, FrameProvider, FrameRange,
        MemoryError, PagePermissions, PhysAddr, PhysicalMemory, Translation, PAGE_SIZE,
    },
};

pub struct D5FrameProvider<'a, A: FrameAlloc> {
    allocator: &'a mut A,
}

impl<'a, A: FrameAlloc> D5FrameProvider<'a, A> {
    pub fn new(allocator: &'a mut A) -> Self {
        Self { allocator }
    }
}

impl<A: FrameAlloc> FrameProvider for D5FrameProvider<'_, A> {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        self.allocator.allocate_frame()
    }

    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        self.allocator.release_frame(frame)
    }
}

pub struct D5PhysicalMemory<'a, M: PhysMem> {
    memory: &'a mut M,
}

impl<'a, M: PhysMem> D5PhysicalMemory<'a, M> {
    pub fn new(memory: &'a mut M) -> Self {
        Self { memory }
    }
}

impl<M: PhysMem> PhysicalMemory for D5PhysicalMemory<'_, M> {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        self.memory.read_u64(address)
    }

    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError> {
        self.memory.write_u64(address, value)
    }

    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError> {
        self.memory.read_bytes(address, output)
    }

    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError> {
        self.memory.write_bytes(address, input)
    }

    fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        self.memory.zero_frame(frame)
    }
}


/// Address-space view that keeps D5's page-table ownership and physical-memory rollback
/// authoritative while exposing the shared contract to canonical runtime callers.
pub struct D5AddressSpaceBackend<'a, M: PhysMem, A: FrameAlloc> {
    space: &'a mut crate::address_space::AddressSpace,
    memory: &'a mut M,
    frames: &'a mut A,
}

impl<'a, M: PhysMem, A: FrameAlloc> D5AddressSpaceBackend<'a, M, A> {
    pub fn new(
        space: &'a mut crate::address_space::AddressSpace,
        memory: &'a mut M,
        frames: &'a mut A,
    ) -> Self {
        Self { space, memory, frames }
    }
}

fn map_space_error(error: crate::address_space::Error) -> MemoryError {
    use crate::address_space::Error;
    match error {
        Error::NoFrames => MemoryError::OutOfFrames,
        Error::NoSuchRegion | Error::NotMapped => MemoryError::NotMapped,
        Error::Wx => MemoryError::WriteExecuteViolation,
        Error::Phys => MemoryError::PhysicalAccessFailed,
        Error::Active => MemoryError::ActiveAddressSpace,
        Error::Perm | Error::NotUser | Error::BadPerms => MemoryError::PermissionDenied,
        Error::Overlap => MemoryError::MappingExists,
        Error::Misaligned | Error::BadFrame => MemoryError::Misaligned,
        _ => MemoryError::BackendUnavailable,
    }
}

impl<M: PhysMem, A: FrameAlloc> AddressSpaceBackend for D5AddressSpaceBackend<'_, M, A> {
    type Mapping = FrameRange;

    fn root_frame(&self) -> Result<FrameAddr, MemoryError> {
        FrameAddr::new(self.space.cr3_value())
    }

    fn map_region(
        &mut self,
        virtual_address: u64,
        frames: FrameRange,
        permissions: PagePermissions,
    ) -> Result<Self::Mapping, MemoryError> {
        let frames = FrameRange::new(frames.start, frames.pages)?;
        let permissions = permissions.validate()?;
        if !permissions.user {
            return Err(MemoryError::PermissionDenied);
        }
        self.space
            .map_contiguous_frames(
                self.memory,
                self.frames,
                virtual_address,
                frames.start.get(),
                frames.pages,
                crate::address_space::Perms {
                    read: true,
                    write: permissions.writable,
                    exec: permissions.executable,
                    user: true,
                },
            )
            .map_err(map_space_error)?;
        Ok(frames)
    }

    fn unmap_region(&mut self, virtual_address: u64) -> Result<FrameRange, MemoryError> {
        let region = self
            .space
            .region_at(virtual_address)
            .copied()
            .ok_or(MemoryError::NotMapped)?;
        if region.owned {
            return Err(MemoryError::OwnershipMismatch);
        }
        let (physical, _) = self
            .space
            .translate(self.memory, virtual_address)
            .map_err(map_space_error)?
            .ok_or(MemoryError::NotMapped)?;
        let start = FrameAddr::new(physical)?;
        let pages = (region.end - region.start) / crate::address_space::PAGE;
        let range = FrameRange::new(start, pages)?;
        self.space
            .unmap_region(self.memory, self.frames, virtual_address)
            .map_err(map_space_error)?;
        Ok(range)
    }

    fn translate(&self, virtual_address: u64) -> Result<Option<Translation>, MemoryError> {
        self.space
            .translate(self.memory, virtual_address)
            .map_err(map_space_error)?
            .map(|(physical, permissions)| {
                Ok(Translation {
                    physical: PhysAddr::new(physical)?,
                    page_size: PAGE_SIZE,
                    permissions: PagePermissions {
                        writable: permissions.write,
                        executable: permissions.exec,
                        user: permissions.user,
                    },
                })
            })
            .transpose()
    }
}

impl<M: PhysMem, A: FrameAlloc> AddressSpaceLifecycle for D5AddressSpaceBackend<'_, M, A> {
    fn ensure_inactive(&self, active_roots: &[FrameAddr]) -> Result<(), MemoryError> {
        let root = self.root_frame()?;
        if self.space.is_active() || active_roots.contains(&root) {
            return Err(MemoryError::ActiveAddressSpace);
        }
        Ok(())
    }
}

