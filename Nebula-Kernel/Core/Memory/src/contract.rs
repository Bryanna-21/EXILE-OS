//! Canonical, allocation-free memory contract shared by Nebula kernel backends.
//!
//! This crate deliberately owns only the cross-backend contract. It does not allocate frames,
//! edit page tables, or claim that the EUK and OMNI runtime adapters have already converged.
//! Backends must preserve allocation ownership and report failures rather than silently ignore
//! invalid frees, physical-memory faults, or partial mapping operations.
//!
//! SPDX-License-Identifier: Apache-2.0
#![no_std]

pub const PAGE_SIZE: u64 = 4096;
/// x86-64 architectural physical-address ceiling (exclusive).
pub const PHYSICAL_ADDRESS_LIMIT: u64 = 1 << 52;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct PhysAddr(u64);

impl PhysAddr {
    pub const ZERO: Self = Self(0);

    pub const fn new(value: u64) -> Result<Self, MemoryError> {
        if value >= PHYSICAL_ADDRESS_LIMIT {
            return Err(MemoryError::AddressOutOfRange);
        }
        if value % PAGE_SIZE != 0 {
            return Err(MemoryError::Misaligned);
        }
        Ok(Self(value))
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn checked_add_pages(self, pages: u64) -> Result<Self, MemoryError> {
        if pages == 0 {
            return Err(MemoryError::ZeroLength);
        }
        let bytes = match pages.checked_mul(PAGE_SIZE) {
            Some(value) => value,
            None => return Err(MemoryError::AddressOverflow),
        };
        let end = match self.0.checked_add(bytes) {
            Some(value) => value,
            None => return Err(MemoryError::AddressOverflow),
        };
        if end > PHYSICAL_ADDRESS_LIMIT {
            return Err(MemoryError::AddressOutOfRange);
        }
        Ok(Self(end))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRange {
    pub start: PhysAddr,
    pub pages: u64,
}

impl FrameRange {
    pub const fn new(start: PhysAddr, pages: u64) -> Result<Self, MemoryError> {
        if pages == 0 {
            return Err(MemoryError::ZeroLength);
        }
        let _ = match start.checked_add_pages(pages) {
            Ok(end) => end,
            Err(error) => return Err(error),
        };
        Ok(Self { start, pages })
    }

    pub const fn end_exclusive(self) -> Result<PhysAddr, MemoryError> {
        self.start.checked_add_pages(self.pages)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryError {
    Misaligned,
    AddressOutOfRange,
    AddressOverflow,
    ZeroLength,
    OutOfFrames,
    NotAllocated,
    OwnershipMismatch,
    PhysicalAccessFailed,
    MappingExists,
    NotMapped,
    PermissionDenied,
    WriteExecuteViolation,
    ActiveAddressSpace,
    ShootdownFailed,
    BackendUnavailable,
}

/// Permissions are leaf-level policy. Hardware backends must additionally enforce supervisor/user
/// access through every paging level and must never weaken these requested permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PagePermissions {
    pub writable: bool,
    pub executable: bool,
    pub user: bool,
}

impl PagePermissions {
    pub const KERNEL_RO: Self = Self { writable: false, executable: false, user: false };
    pub const KERNEL_RW: Self = Self { writable: true, executable: false, user: false };
    pub const KERNEL_RX: Self = Self { writable: false, executable: true, user: false };
    pub const USER_RO: Self = Self { writable: false, executable: false, user: true };
    pub const USER_RW: Self = Self { writable: true, executable: false, user: true };
    pub const USER_RX: Self = Self { writable: false, executable: true, user: true };

    pub const fn validate(self) -> Result<Self, MemoryError> {
        if self.writable && self.executable {
            Err(MemoryError::WriteExecuteViolation)
        } else {
            Ok(self)
        }
    }
}

/// Physical frame ownership is explicit: a successful allocation transfers one frame to the
/// caller, and release must reject foreign, stale, or already-released frames.
pub trait FrameProvider {
    fn allocate_frame(&mut self) -> Result<PhysAddr, MemoryError>;
    fn release_frame(&mut self, frame: PhysAddr) -> Result<(), MemoryError>;
}

/// Physical-memory access is fallible. A backend backed by an identity map must still validate
/// its mapped bounds before implementing these methods.
pub trait PhysicalMemory {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError>;
    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError>;
    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError>;
    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError>;
    fn zero_frame(&mut self, frame: PhysAddr) -> Result<(), MemoryError>;
}

/// Common address-space operations. Destruction is intentionally not part of this trait:
/// callers must first prove that no CPU is executing the root and that all required TLB
/// invalidations have been acknowledged, then invoke the backend's ownership-aware teardown.
pub trait AddressSpaceBackend {
    type Mapping;

    fn root(&self) -> PhysAddr;
    fn map(
        &mut self,
        virtual_address: u64,
        frames: FrameRange,
        permissions: PagePermissions,
    ) -> Result<Self::Mapping, MemoryError>;
    fn unmap(&mut self, virtual_address: u64) -> Result<FrameRange, MemoryError>;
    fn translate(&self, virtual_address: u64) -> Result<Option<PhysAddr>, MemoryError>;
    fn is_active(&self, root: PhysAddr) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_addresses_require_page_alignment_and_architectural_range() {
        assert_eq!(PhysAddr::new(0x2000).unwrap().get(), 0x2000);
        assert_eq!(PhysAddr::new(0x2001), Err(MemoryError::Misaligned));
        assert_eq!(PhysAddr::new(PHYSICAL_ADDRESS_LIMIT), Err(MemoryError::AddressOutOfRange));
    }

    #[test]
    fn frame_ranges_are_nonempty_and_checked_for_overflow() {
        let start = PhysAddr::new(0x1000).unwrap();
        assert_eq!(FrameRange::new(start, 0), Err(MemoryError::ZeroLength));
        assert_eq!(FrameRange::new(start, 2).unwrap().end_exclusive().unwrap().get(), 0x3000);
        let last = PhysAddr::new(PHYSICAL_ADDRESS_LIMIT - PAGE_SIZE).unwrap();
        assert_eq!(FrameRange::new(last, 1), Err(MemoryError::AddressOutOfRange));
    }

    #[test]
    fn permission_contract_rejects_write_execute() {
        assert_eq!(PagePermissions::USER_RW.validate(), Ok(PagePermissions::USER_RW));
        assert_eq!(
            PagePermissions { writable: true, executable: true, user: true }.validate(),
            Err(MemoryError::WriteExecuteViolation)
        );
    }

    #[test]
    fn range_arithmetic_rejects_multiplication_overflow() {
        let start = PhysAddr::new(0x1000).unwrap();
        assert_eq!(start.checked_add_pages(u64::MAX), Err(MemoryError::AddressOverflow));
    }
}
