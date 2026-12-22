//! Adapters from EUK D5's checked memory traits to the source-shared Nebula contract.
//! The D5 backend remains authoritative for address-space mapping and rollback.
//! SPDX-License-Identifier: Apache-2.0

use crate::{
    address_space::{FrameAlloc, PhysMem},
    nebula_memory_contract::{
        AddressSpaceBackend, AddressSpaceLifecycle, FrameAddr, FrameProvider, FrameRange,
        MemoryError, PAGE_SIZE, PagePermissions, PhysAddr, PhysicalMemory, TlbInvalidator,
        Translation,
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
        Self {
            space,
            memory,
            frames,
        }
    }

    /// Production K4 teardown path: serialize activation/reclamation, prove no online CPU
    /// publishes this root, complete an acknowledged all-CPU TLB shootdown, then reclaim.
    /// The transition guard remains held until D5 has finished releasing its frames.
    #[cfg(all(euk_k4_smp, target_arch = "x86_64", not(test)))]
    pub fn destroy_after_smp_shootdown(self) -> Result<(), MemoryError> {
        let transition = crate::k4::cross_cpu_teardown::lock_address_space_transitions()
            .map_err(|_| MemoryError::BackendUnavailable)?;
        crate::k4::cross_cpu_teardown::invalidate_before_reclaim_locked(
            &transition,
            self.space.cr3_value(),
        )
        .map_err(|error| match error {
            crate::k4::cross_cpu_teardown::ReclaimGateError::ActiveOnCpu { .. } => {
                MemoryError::ActiveAddressSpace
            }
            crate::k4::cross_cpu_teardown::ReclaimGateError::Shootdown(_) => {
                MemoryError::ShootdownFailed
            }
            crate::k4::cross_cpu_teardown::ReclaimGateError::TransitionBusy
            | crate::k4::cross_cpu_teardown::ReclaimGateError::HardwareUnavailable => {
                MemoryError::BackendUnavailable
            }
        })?;
        self.space
            .destroy(self.memory, self.frames)
            .map_err(map_space_error)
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

/// Adapts EUK's existing local/cluster TLB invalidator to the shared Nebula memory contract.
///
/// If `inner` is a K4 `ClusterTlb`, its target mask must be the complete set of CPUs that
/// can hold this address space. The legacy VM invalidator has no root parameter, so this
/// adapter deliberately does not infer or fabricate an active-CPU mask.
pub struct EukClusterTlbAdapter<T: crate::e3::vm::tlb::TlbInvalidator> {
    inner: T,
}

impl<T: crate::e3::vm::tlb::TlbInvalidator> EukClusterTlbAdapter<T> {
    pub fn new(inner: T) -> Self {
        Self { inner }
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut T {
        &mut self.inner
    }
}

fn canonical_address(address: u64) -> bool {
    (address >> 47) == 0 || (address >> 47) == 0x1_FFFF
}

impl<T: crate::e3::vm::tlb::TlbInvalidator> TlbInvalidator for EukClusterTlbAdapter<T> {
    fn invalidate_range(
        &mut self,
        _root: FrameAddr,
        virtual_start: u64,
        pages: u64,
    ) -> Result<(), MemoryError> {
        if pages == 0 {
            return Err(MemoryError::ZeroLength);
        }
        if virtual_start % PAGE_SIZE != 0 {
            return Err(MemoryError::Misaligned);
        }
        let bytes = pages
            .checked_mul(PAGE_SIZE)
            .ok_or(MemoryError::AddressOverflow)?;
        let end = virtual_start
            .checked_add(bytes)
            .ok_or(MemoryError::AddressOverflow)?;
        if !canonical_address(virtual_start) || !canonical_address(end - 1) {
            return Err(MemoryError::AddressOutOfRange);
        }

        // The K4 shootdown implementation normalises large ranges to a full flush.
        if pages > 32 {
            return self
                .inner
                .invalidate_all()
                .map_err(|_| MemoryError::ShootdownFailed);
        }
        for page in 0..pages {
            let offset = page
                .checked_mul(PAGE_SIZE)
                .ok_or(MemoryError::AddressOverflow)?;
            let address = virtual_start
                .checked_add(offset)
                .ok_or(MemoryError::AddressOverflow)?;
            self.inner
                .invalidate_page(address)
                .map_err(|_| MemoryError::ShootdownFailed)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod shared_tlb_tests {
    use super::*;
    use crate::e3::vm::tlb::TlbError;
    extern crate std;
    use std::vec::Vec;

    struct FakeTlb {
        pages: Vec<u64>,
        full_flushes: usize,
        fail: bool,
    }

    impl crate::e3::vm::tlb::TlbInvalidator for FakeTlb {
        fn invalidate_page(&mut self, virtual_address: u64) -> Result<(), TlbError> {
            if self.fail {
                return Err(TlbError::InjectedFailure);
            }
            self.pages.push(virtual_address);
            Ok(())
        }

        fn invalidate_all(&mut self) -> Result<(), TlbError> {
            if self.fail {
                return Err(TlbError::InjectedFailure);
            }
            self.full_flushes += 1;
            Ok(())
        }
    }

    #[test]
    fn shared_tlb_adapter_batches_small_ranges_and_degrades_large_ranges_to_full_flush() {
        let root = FrameAddr::new(0x1000).unwrap();
        let fake = FakeTlb {
            pages: Vec::new(),
            full_flushes: 0,
            fail: false,
        };
        let mut adapter = EukClusterTlbAdapter::new(fake);
        adapter.invalidate_range(root, 0x4000, 2).unwrap();
        assert_eq!(adapter.inner().pages, [0x4000, 0x5000]);
        adapter.invalidate_range(root, 0x8000, 33).unwrap();
        assert_eq!(adapter.inner().full_flushes, 1);
    }

    #[test]
    fn shared_tlb_adapter_fails_closed_on_bad_ranges_and_hardware_errors() {
        let root = FrameAddr::new(0x1000).unwrap();
        let fake = FakeTlb {
            pages: Vec::new(),
            full_flushes: 0,
            fail: true,
        };
        let mut adapter = EukClusterTlbAdapter::new(fake);
        assert_eq!(
            adapter.invalidate_range(root, 0x4000, 0),
            Err(MemoryError::ZeroLength)
        );
        assert_eq!(
            adapter.invalidate_range(root, 0x4001, 1),
            Err(MemoryError::Misaligned)
        );
        assert_eq!(
            adapter.invalidate_range(root, 0x4000, 1),
            Err(MemoryError::ShootdownFailed)
        );
    }
}
