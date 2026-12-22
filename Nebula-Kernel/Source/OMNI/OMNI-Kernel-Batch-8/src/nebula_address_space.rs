//! OMNI Batch 8 address-space adapter for the shared Nebula memory contract.
//!
//! The mapper remains the page-table implementation. This adapter adds bounded mapping
//! ownership records and fail-closed behavior after an unexpected partial map/unmap failure.
//! Empty intermediate tables are retained until destroy_tables(), matching the legacy mapper's
//! reclamation model; callers must ensure the address space is inactive before destruction.
//! SPDX-License-Identifier: Apache-2.0

use crate::nebula_memory_contract::{
    AddressSpaceBackend, AddressSpaceLifecycle, FrameAddr, FrameRange, MemoryError,
    PagePermissions, PhysAddr, Translation as ContractTranslation,
};
use crate::paging::{
    FrameSource, MapError, Mapper, PAGE_SIZE, Perms, PhysMem, Translation, UserWindow,
};

#[derive(Clone, Copy)]
struct MappingRecord {
    virtual_start: u64,
    frames: FrameRange,
    permissions: PagePermissions,
    owned: bool,
}

/// Bounded contract view over an OMNI Mapper. It records whether each leaf frame was supplied
/// by the caller or allocated by this adapter, so teardown cannot free caller-owned frames.
/// A partial mapping failure poisons the view until checked page-table cleanup.
pub struct OmniAddressSpaceBackend<'a, M: PhysMem, A: FrameSource, const N: usize> {
    mapper: Mapper<'a, M, A>,
    mappings: [Option<MappingRecord>; N],
    poisoned: bool,
}

impl<'a, M: PhysMem, A: FrameSource, const N: usize> OmniAddressSpaceBackend<'a, M, A, N> {
    pub fn new(mapper: Mapper<'a, M, A>) -> Self {
        Self {
            mapper,
            mappings: [None; N],
            poisoned: false,
        }
    }

    pub fn is_poisoned(&self) -> bool {
        self.poisoned
    }

    /// Construct a fresh mapper-backed address space.
    pub fn create(
        memory: &'a mut M,
        frames: &'a mut A,
        window: UserWindow,
    ) -> Result<Self, MemoryError> {
        Mapper::new(memory, frames, window)
            .map(Self::new)
            .map_err(map_error)
    }

    /// Reopen a previously registered root for teardown or further mapping.
    pub fn from_root(
        memory: &'a mut M,
        frames: &'a mut A,
        root: u64,
        window: UserWindow,
    ) -> Result<Self, MemoryError> {
        Mapper::from_root(memory, frames, root, window)
            .map(Self::new)
            .map_err(map_error)
    }

    /// Raw root accessor retained for the existing boot/CR3 registry ABI.
    pub fn root(&self) -> u64 {
        self.mapper.root()
    }

    /// Kernel-image mapping remains an architecture-owned operation. It uses the same
    /// shared PhysicalMemory/FrameProvider-backed Mapper but does not enter the user-region
    /// ownership registry.
    pub fn map_kernel_range_4k(
        &mut self,
        virtual_address: u64,
        physical_address: u64,
        length: u64,
        permissions: Perms,
    ) -> Result<(), MapError> {
        if permissions.user {
            return Err(MapError::UserWindow);
        }
        self.mapper
            .map_range_4k(virtual_address, physical_address, length, permissions)
    }

    pub fn map_kernel_range_best(
        &mut self,
        virtual_address: u64,
        physical_address: u64,
        length: u64,
        permissions: Perms,
    ) -> Result<(), MapError> {
        if permissions.user {
            return Err(MapError::UserWindow);
        }
        self.mapper
            .map_range_best(virtual_address, physical_address, length, permissions)
    }

    pub fn map_4k(
        &mut self,
        virtual_address: u64,
        physical_address: u64,
        permissions: Perms,
    ) -> Result<(), MemoryError> {
        let frame = FrameAddr::new(physical_address)?;
        let range = FrameRange::new(frame, 1)?;
        self.map_region(
            virtual_address,
            range,
            PagePermissions {
                writable: permissions.write,
                executable: permissions.exec,
                user: permissions.user,
            },
        )?;
        Ok(())
    }

    pub fn map_range_4k(
        &mut self,
        virtual_address: u64,
        physical_address: u64,
        length: u64,
        permissions: Perms,
    ) -> Result<(), MemoryError> {
        if length == 0 || length % PAGE_SIZE != 0 {
            return Err(MemoryError::Misaligned);
        }
        let pages = length / PAGE_SIZE;
        let range = FrameRange::new(FrameAddr::new(physical_address)?, pages)?;
        self.map_region(
            virtual_address,
            range,
            PagePermissions {
                writable: permissions.write,
                executable: permissions.exec,
                user: permissions.user,
            },
        )?;
        Ok(())
    }

    pub fn unmap_4k(&mut self, virtual_address: u64) -> Result<u64, MemoryError> {
        let range = self.unmap_region(virtual_address)?;
        if range.pages != 1 {
            return Err(MemoryError::BackendUnavailable);
        }
        Ok(range.start.get())
    }

    pub fn translate_raw(&self, virtual_address: u64) -> Option<Translation> {
        self.mapper.translate(virtual_address)
    }

    pub fn map_allocated_4k(
        &mut self,
        virtual_address: u64,
        permissions: Perms,
    ) -> Result<u64, MemoryError> {
        self.ensure_healthy()?;
        let slot = self
            .mappings
            .iter()
            .position(Option::is_none)
            .ok_or(MemoryError::BackendUnavailable)?;
        let physical = self
            .mapper
            .map_allocated_4k(virtual_address, permissions)
            .map_err(map_error)?;
        let frame = match FrameAddr::new(physical) {
            Ok(frame) => frame,
            Err(error) => {
                let _ = self.mapper.unmap_release_4k(virtual_address);
                return Err(error);
            }
        };
        let range = FrameRange::new(frame, 1)?;
        self.mappings[slot] = Some(MappingRecord {
            virtual_start: virtual_address,
            frames: range,
            permissions: PagePermissions {
                writable: permissions.write,
                executable: permissions.exec,
                user: permissions.user,
            },
            owned: true,
        });
        Ok(physical)
    }

    pub fn unmap_release_4k(&mut self, virtual_address: u64) -> Result<u64, MemoryError> {
        self.ensure_healthy()?;
        let slot = self
            .mappings
            .iter()
            .position(|record| {
                record.is_some_and(|record| {
                    record.virtual_start == virtual_address && record.frames.pages == 1
                })
            })
            .ok_or(MemoryError::NotMapped)?;
        let physical = self
            .mapper
            .unmap_release_4k(virtual_address)
            .map_err(map_error)?;
        self.mappings[slot] = None;
        Ok(physical)
    }

    /// Reclaims owned user mappings only after the caller supplies a complete active-root
    /// snapshot. The backend also rejects a root that appears in that snapshot.
    pub fn destroy_owned_user_space_checked(
        self,
        active_roots: &[FrameAddr],
    ) -> Result<(), MemoryError> {
        self.ensure_inactive(active_roots)?;
        if self.mappings.iter().flatten().any(|record| !record.owned) {
            return Err(MemoryError::OwnershipMismatch);
        }
        self.mapper.destroy_owned_user_space().map_err(map_error)
    }

    /// Reclaims page-table frames only after the caller supplies a complete active-root
    /// snapshot. This preflight does not perform TLB shootdown; callers must complete and
    /// acknowledge shootdown before invoking teardown.
    pub fn destroy_tables_checked(self, active_roots: &[FrameAddr]) -> Result<(), MemoryError> {
        self.ensure_inactive(active_roots)?;
        if self.mappings.iter().flatten().any(|record| record.owned) {
            return Err(MemoryError::OwnershipMismatch);
        }
        self.mapper.destroy_tables().map_err(map_error)
    }

    fn ensure_healthy(&self) -> Result<(), MemoryError> {
        if self.poisoned {
            Err(MemoryError::BackendUnavailable)
        } else {
            Ok(())
        }
    }
}

fn map_error(error: MapError) -> MemoryError {
    match error {
        MapError::Misaligned => MemoryError::Misaligned,
        MapError::NonCanonical | MapError::PhysRange => MemoryError::AddressOutOfRange,
        MapError::WxViolation => MemoryError::WriteExecuteViolation,
        MapError::UserWindow => MemoryError::PermissionDenied,
        MapError::NoFrame => MemoryError::OutOfFrames,
        MapError::AlreadyMapped | MapError::HugeConflict => MemoryError::MappingExists,
        MapError::NotMapped => MemoryError::NotMapped,
        MapError::Overflow => MemoryError::AddressOverflow,
        MapError::FreeFrame | MapError::BackendUnavailable => MemoryError::BackendUnavailable,
        MapError::PhysicalAccess => MemoryError::PhysicalAccessFailed,
    }
}

impl<M: PhysMem, A: FrameSource, const N: usize> AddressSpaceBackend
    for OmniAddressSpaceBackend<'_, M, A, N>
{
    type Mapping = FrameRange;

    fn root_frame(&self) -> Result<FrameAddr, MemoryError> {
        FrameAddr::new(self.mapper.root())
    }

    fn map_region(
        &mut self,
        virtual_address: u64,
        frames: FrameRange,
        permissions: PagePermissions,
    ) -> Result<Self::Mapping, MemoryError> {
        self.ensure_healthy()?;
        let frames = FrameRange::new(frames.start, frames.pages)?;
        let permissions = permissions.validate()?;
        let slot = self
            .mappings
            .iter()
            .position(Option::is_none)
            .ok_or(MemoryError::BackendUnavailable)?;
        let bytes = frames
            .pages
            .checked_mul(PAGE_SIZE)
            .ok_or(MemoryError::AddressOverflow)?;
        virtual_address
            .checked_add(bytes)
            .ok_or(MemoryError::AddressOverflow)?;
        let perms = Perms {
            write: permissions.writable,
            exec: permissions.executable,
            user: permissions.user,
        };
        let mut mapped = 0u64;
        while mapped < frames.pages {
            let va = virtual_address + mapped * PAGE_SIZE;
            let pa = frames.start.get() + mapped * PAGE_SIZE;
            if let Err(error) = self.mapper.map_4k(va, pa, perms) {
                for index in (0..mapped).rev() {
                    let _ = self.mapper.unmap_4k(virtual_address + index * PAGE_SIZE);
                }
                // The legacy mapper can leave empty intermediate tables after a failed walk.
                // Do not continue allocating through a partially failed backend; teardown
                // reclaims those tables deterministically.
                self.poisoned = true;
                return Err(map_error(error));
            }
            mapped += 1;
        }
        let record = MappingRecord {
            virtual_start: virtual_address,
            frames,
            permissions,
            owned: false,
        };
        self.mappings[slot] = Some(record);
        Ok(frames)
    }

    fn unmap_region(&mut self, virtual_address: u64) -> Result<FrameRange, MemoryError> {
        self.ensure_healthy()?;
        let slot = self
            .mappings
            .iter()
            .position(|record| record.is_some_and(|record| record.virtual_start == virtual_address))
            .ok_or(MemoryError::NotMapped)?;
        let record = self.mappings[slot].ok_or(MemoryError::NotMapped)?;

        // Validate the entire mapping before mutating any PTE.
        for index in 0..record.frames.pages {
            let va = virtual_address + index * PAGE_SIZE;
            let expected = record.frames.start.get() + index * PAGE_SIZE;
            let actual = self
                .mapper
                .translate_checked(va)
                .map_err(map_error)?
                .ok_or(MemoryError::NotMapped)?
                .phys;
            if actual != expected {
                return Err(MemoryError::OwnershipMismatch);
            }
        }

        let mut removed = 0u64;
        while removed < record.frames.pages {
            let va = virtual_address + removed * PAGE_SIZE;
            let expected = record.frames.start.get() + removed * PAGE_SIZE;
            match self.mapper.unmap_4k(va) {
                Ok(actual) if actual == expected => removed += 1,
                Ok(_) => {
                    self.poisoned = true;
                    return Err(MemoryError::OwnershipMismatch);
                }
                Err(error) => {
                    // Restore prior PTEs if a later unmap unexpectedly fails.
                    let perms = Perms {
                        write: record.permissions.writable,
                        exec: record.permissions.executable,
                        user: record.permissions.user,
                    };
                    let mut restored = true;
                    for index in 0..removed {
                        let va = virtual_address + index * PAGE_SIZE;
                        let pa = record.frames.start.get() + index * PAGE_SIZE;
                        restored &= self.mapper.map_4k(va, pa, perms).is_ok();
                    }
                    if !restored {
                        self.poisoned = true;
                    }
                    return Err(map_error(error));
                }
            }
        }
        self.mappings[slot] = None;
        Ok(record.frames)
    }

    fn translate(&self, virtual_address: u64) -> Result<Option<ContractTranslation>, MemoryError> {
        self.ensure_healthy()?;
        self.mapper
            .translate_checked(virtual_address)
            .map_err(map_error)?
            .map(|translation| {
                Ok(ContractTranslation {
                    physical: PhysAddr::new(translation.phys)?,
                    page_size: translation.size,
                    permissions: PagePermissions {
                        writable: translation.write,
                        executable: translation.exec,
                        user: translation.user,
                    },
                })
            })
            .transpose()
    }
}

impl<M: PhysMem, A: FrameSource, const N: usize> AddressSpaceLifecycle
    for OmniAddressSpaceBackend<'_, M, A, N>
{
    fn ensure_inactive(&self, active_roots: &[FrameAddr]) -> Result<(), MemoryError> {
        // A poisoned mapper must still permit checked teardown; poisoning blocks new mappings,
        // not reclamation of its own tables after the root is proven inactive.
        let root = self.root_frame()?;
        if active_roots.contains(&root) {
            return Err(MemoryError::ActiveAddressSpace);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::FrameAllocator;
    use crate::nebula_memory_contract::PhysicalMemory;
    use crate::paging::UserWindow;
    use std::vec;
    use std::vec::Vec;

    const BASE: u64 = 0x10_0000;
    const WINDOW_START: u64 = 0x4000_0000;

    struct FakeMemory {
        bytes: Vec<u8>,
    }

    impl FakeMemory {
        fn new() -> Self {
            Self {
                bytes: vec![0; 0x10_0000],
            }
        }

        fn offset(&self, address: u64, length: usize) -> usize {
            let offset = (address - BASE) as usize;
            assert!(offset + length <= self.bytes.len());
            offset
        }
    }

    impl PhysicalMemory for FakeMemory {
        fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
            let phys = address.get();
            let offset = self.offset(phys, 8);
            Ok(u64::from_le_bytes(
                self.bytes[offset..offset + 8].try_into().unwrap(),
            ))
        }

        fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError> {
            let phys = address.get();
            let offset = self.offset(phys, 8);
            self.bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
            Ok(())
        }

        fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError> {
            let offset = self.offset(address.get(), output.len());
            output.copy_from_slice(&self.bytes[offset..offset + output.len()]);
            Ok(())
        }

        fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError> {
            let offset = self.offset(address.get(), input.len());
            self.bytes[offset..offset + input.len()].copy_from_slice(input);
            Ok(())
        }

        fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
            let phys = frame.get();
            let offset = self.offset(phys, PAGE_SIZE as usize);
            self.bytes[offset..offset + PAGE_SIZE as usize].fill(0);
            Ok(())
        }
    }

    fn setup() -> (FakeMemory, FrameAllocator, u64, u64) {
        let memory = FakeMemory::new();
        let mut frames = FrameAllocator::new();
        frames.add_range(BASE, BASE + 0x10_0000);
        let first = frames.alloc().unwrap();
        let second = frames.alloc().unwrap();
        assert_eq!(second, first + PAGE_SIZE);
        (memory, frames, first, second)
    }

    #[test]
    fn teardown_preflight_rejects_any_reported_active_root() {
        let (mut memory, mut frames, _, _) = setup();
        let mapper = Mapper::new(
            &mut memory,
            &mut frames,
            UserWindow {
                start: WINDOW_START,
                end: WINDOW_START + 0x10_000,
            },
        )
        .unwrap();
        let backend = OmniAddressSpaceBackend::<_, _, 8>::new(mapper);
        let root = backend.root_frame().unwrap();
        assert_eq!(backend.ensure_inactive(&[]), Ok(()));
        assert_eq!(
            backend.ensure_inactive(&[root]),
            Err(MemoryError::ActiveAddressSpace)
        );
    }

    #[test]
    fn shared_address_space_maps_translates_and_unmaps_caller_owned_frames() {
        let (mut memory, mut frames, first, second) = setup();
        let mapper = Mapper::new(
            &mut memory,
            &mut frames,
            UserWindow {
                start: WINDOW_START,
                end: WINDOW_START + 0x10_000,
            },
        )
        .unwrap();
        let mut backend = OmniAddressSpaceBackend::<_, _, 8>::new(mapper);
        let range = FrameRange::new(FrameAddr::new(first).unwrap(), 2).unwrap();
        backend
            .map_region(WINDOW_START, range, PagePermissions::USER_RW)
            .unwrap();
        let translation = backend
            .translate(WINDOW_START + PAGE_SIZE + 17)
            .unwrap()
            .unwrap();
        assert_eq!(translation.physical.get(), second + 17);
        assert_eq!(translation.page_size, PAGE_SIZE);
        assert_eq!(translation.permissions, PagePermissions::USER_RW);
        assert_eq!(backend.unmap_region(WINDOW_START).unwrap(), range);
        let root = backend.root_frame().unwrap();
        assert_eq!(
            backend.ensure_inactive(&[root]),
            Err(MemoryError::ActiveAddressSpace)
        );
        assert_eq!(backend.ensure_inactive(&[]), Ok(()));
        backend
            .destroy_tables_checked(&[])
            .expect("inactive root can be reclaimed after empty complete-root snapshot");
        assert_eq!(frames.free(first), Ok(()));
        assert_eq!(frames.free(second), Ok(()));
    }

    #[test]
    fn kernel_mapping_helpers_reject_untracked_user_leaves() {
        let (mut memory, mut frames, first, second) = setup();
        let mapper = Mapper::new(
            &mut memory,
            &mut frames,
            UserWindow {
                start: WINDOW_START,
                end: WINDOW_START + 0x10_000,
            },
        )
        .unwrap();
        let mut backend = OmniAddressSpaceBackend::<_, _, 8>::new(mapper);
        assert_eq!(
            backend.map_kernel_range_4k(WINDOW_START, first, PAGE_SIZE, Perms::USER_RW),
            Err(MapError::UserWindow)
        );
        assert_eq!(
            backend.map_kernel_range_best(WINDOW_START, first, PAGE_SIZE, Perms::USER_RW),
            Err(MapError::UserWindow)
        );
        backend.destroy_tables_checked(&[]).unwrap();
        assert_eq!(frames.free(first), Ok(()));
        assert_eq!(frames.free(second), Ok(()));
    }

    #[test]
    fn owned_teardown_refuses_to_release_caller_owned_leaf_frames() {
        let (mut memory, mut frames, first, second) = setup();
        let window = UserWindow {
            start: WINDOW_START,
            end: WINDOW_START + 0x10_000,
        };
        let mapper = Mapper::new(&mut memory, &mut frames, window).unwrap();
        let mut backend = OmniAddressSpaceBackend::<_, _, 8>::new(mapper);
        let root = backend.root();
        let range = FrameRange::new(FrameAddr::new(first).unwrap(), 1).unwrap();
        backend
            .map_region(WINDOW_START, range, PagePermissions::USER_RW)
            .unwrap();

        assert_eq!(
            backend.destroy_owned_user_space_checked(&[]),
            Err(MemoryError::OwnershipMismatch)
        );

        // The failed ownership preflight must leave the page tables and caller-owned leaf intact.
        let mut mapper = Mapper::from_root(&mut memory, &mut frames, root, window).unwrap();
        assert_eq!(mapper.unmap_4k(WINDOW_START), Ok(first));
        mapper.destroy_tables().unwrap();
        assert_eq!(frames.free(first), Ok(()));
        assert_eq!(frames.free(second), Ok(()));
    }

    #[test]
    fn partial_mapping_failure_rolls_back_leaves_and_poisons_backend() {
        let (mut memory, mut frames, first, second) = setup();
        let mapper = Mapper::new(
            &mut memory,
            &mut frames,
            UserWindow {
                start: WINDOW_START,
                end: WINDOW_START + 0x10_000,
            },
        )
        .unwrap();
        let mut backend = OmniAddressSpaceBackend::<_, _, 8>::new(mapper);
        let existing = FrameRange::new(FrameAddr::new(second).unwrap(), 1).unwrap();
        backend
            .map_region(WINDOW_START + PAGE_SIZE, existing, PagePermissions::USER_RW)
            .unwrap();
        let attempt = FrameRange::new(FrameAddr::new(first).unwrap(), 2).unwrap();
        assert_eq!(
            backend.map_region(WINDOW_START, attempt, PagePermissions::USER_RW),
            Err(MemoryError::MappingExists)
        );
        assert!(backend.is_poisoned());
        assert_eq!(
            backend.translate_phys(WINDOW_START),
            Err(MemoryError::BackendUnavailable)
        );
        backend.destroy_tables_checked(&[]).unwrap();
        assert_eq!(frames.free(first), Ok(()));
        assert_eq!(frames.free(second), Ok(()));
    }
}
