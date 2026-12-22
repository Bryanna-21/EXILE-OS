//! Source-shared, allocation-free memory contract for Nebula kernel backends.
//!
//! Physical addresses may be byte-granular. Frame addresses are a separate aligned type so
//! physical-memory reads and writes can address offsets without weakening frame ownership.
//! SPDX-License-Identifier: Apache-2.0

pub const PAGE_SIZE: u64 = 4096;
pub const PHYSICAL_ADDRESS_LIMIT: u64 = 1 << 52;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct PhysAddr(u64);

impl PhysAddr {
    pub const fn new(value: u64) -> Result<Self, MemoryError> {
        if value >= PHYSICAL_ADDRESS_LIMIT {
            return Err(MemoryError::AddressOutOfRange);
        }
        Ok(Self(value))
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct FrameAddr(u64);

impl FrameAddr {
    pub const fn new(value: u64) -> Result<Self, MemoryError> {
        if value == 0 || value >= PHYSICAL_ADDRESS_LIMIT {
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
    pub const fn as_phys(self) -> PhysAddr {
        PhysAddr(self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRange {
    pub start: FrameAddr,
    pub pages: u64,
}

impl FrameRange {
    pub const fn new(start: FrameAddr, pages: u64) -> Result<Self, MemoryError> {
        if pages == 0 {
            return Err(MemoryError::ZeroLength);
        }
        let bytes = match pages.checked_mul(PAGE_SIZE) {
            Some(value) => value,
            None => return Err(MemoryError::AddressOverflow),
        };
        let end = match start.get().checked_add(bytes) {
            Some(value) => value,
            None => return Err(MemoryError::AddressOverflow),
        };
        if end > PHYSICAL_ADDRESS_LIMIT {
            return Err(MemoryError::AddressOutOfRange);
        }
        Ok(Self { start, pages })
    }

    pub const fn end_exclusive(self) -> Result<u64, MemoryError> {
        let bytes = match self.pages.checked_mul(PAGE_SIZE) {
            Some(value) => value,
            None => return Err(MemoryError::AddressOverflow),
        };
        match self.start.get().checked_add(bytes) {
            Some(value) if value <= PHYSICAL_ADDRESS_LIMIT => Ok(value),
            Some(_) => Err(MemoryError::AddressOutOfRange),
            None => Err(MemoryError::AddressOverflow),
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PagePermissions {
    pub writable: bool,
    pub executable: bool,
    pub user: bool,
}

impl PagePermissions {
    pub const KERNEL_RO: Self = Self {
        writable: false,
        executable: false,
        user: false,
    };
    pub const KERNEL_RW: Self = Self {
        writable: true,
        executable: false,
        user: false,
    };
    pub const KERNEL_RX: Self = Self {
        writable: false,
        executable: true,
        user: false,
    };
    pub const USER_RO: Self = Self {
        writable: false,
        executable: false,
        user: true,
    };
    pub const USER_RW: Self = Self {
        writable: true,
        executable: false,
        user: true,
    };
    pub const USER_RX: Self = Self {
        writable: false,
        executable: true,
        user: true,
    };

    pub const fn validate(self) -> Result<Self, MemoryError> {
        if self.writable && self.executable {
            Err(MemoryError::WriteExecuteViolation)
        } else {
            Ok(self)
        }
    }
}

pub trait FrameProvider {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError>;
    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError>;
}

pub trait PhysicalMemory {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError>;
    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError>;
    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError>;
    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError>;
    fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError>;
}

/// Effective translation metadata shared by every address-space backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Translation {
    /// Physical address corresponding to the queried virtual byte, including its page offset.
    pub physical: PhysAddr,
    /// Leaf mapping size (normally 4 KiB; large-page backends may report larger sizes).
    pub page_size: u64,
    /// Effective permissions after intersecting all page-table levels.
    pub permissions: PagePermissions,
}

pub trait AddressSpaceBackend {
    type Mapping;

    fn root_frame(&self) -> Result<FrameAddr, MemoryError>;
    fn map_region(
        &mut self,
        virtual_address: u64,
        frames: FrameRange,
        permissions: PagePermissions,
    ) -> Result<Self::Mapping, MemoryError>;
    fn unmap_region(&mut self, virtual_address: u64) -> Result<FrameRange, MemoryError>;
    fn translate(&self, virtual_address: u64) -> Result<Option<Translation>, MemoryError>;

    /// Physical-only compatibility view for callers that do not inspect permissions.
    fn translate_phys(&self, virtual_address: u64) -> Result<Option<PhysAddr>, MemoryError> {
        self.translate(virtual_address)
            .map(|translation| translation.map(|value| value.physical))
    }

    /// Unmap a caller-owned range and complete TLB invalidation before returning its frames.
    ///
    /// If invalidation fails, the page-table mapping is already gone but the caller still owns
    /// the frame range returned by its original map operation. It must quarantine those frames
    /// and retry the invalidation before releasing or reusing them.
    fn unmap_region_with_tlb<I: TlbInvalidator>(
        &mut self,
        virtual_address: u64,
        invalidator: &mut I,
    ) -> Result<FrameRange, MemoryError> {
        let root = self.root_frame()?;
        let frames = self.unmap_region(virtual_address)?;
        invalidator
            .invalidate_range(root, virtual_address, frames.pages)
            .map_err(|_| MemoryError::ShootdownFailed)?;
        Ok(frames)
    }
}

/// Architecture-specific TLB invalidation for an address-space mapping range.
///
/// Implementations must complete local invalidation and any required remote shootdown before
/// returning success. A failed invalidation leaves the caller-owned frames quarantined: the
/// mapping has been removed, but those frames must not be reused until invalidation is retried.
pub trait TlbInvalidator {
    fn invalidate_range(
        &mut self,
        root: FrameAddr,
        virtual_start: u64,
        pages: u64,
    ) -> Result<(), MemoryError>;
}

/// Common preflight contract for address-space teardown.
///
/// `active_roots` must be a stable, complete snapshot of roots active on every online CPU.
/// If a caller cannot prove the snapshot is complete, it must fail closed by including the
/// candidate root. Backends also check any local active-root state they can authoritatively read.
pub trait AddressSpaceLifecycle {
    fn ensure_inactive(&self, active_roots: &[FrameAddr]) -> Result<(), MemoryError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestBackend {
        root: FrameAddr,
        mapping: Option<FrameRange>,
    }

    impl AddressSpaceBackend for TestBackend {
        type Mapping = FrameRange;

        fn root_frame(&self) -> Result<FrameAddr, MemoryError> {
            Ok(self.root)
        }

        fn map_region(
            &mut self,
            _virtual_address: u64,
            frames: FrameRange,
            _permissions: PagePermissions,
        ) -> Result<Self::Mapping, MemoryError> {
            self.mapping = Some(frames);
            Ok(frames)
        }

        fn unmap_region(&mut self, _virtual_address: u64) -> Result<FrameRange, MemoryError> {
            self.mapping.take().ok_or(MemoryError::NotMapped)
        }

        fn translate(&self, _virtual_address: u64) -> Result<Option<Translation>, MemoryError> {
            Ok(None)
        }
    }

    struct RecordingTlb {
        root: Option<FrameAddr>,
        virtual_start: u64,
        pages: u64,
        fail: bool,
    }

    impl TlbInvalidator for RecordingTlb {
        fn invalidate_range(
            &mut self,
            root: FrameAddr,
            virtual_start: u64,
            pages: u64,
        ) -> Result<(), MemoryError> {
            self.root = Some(root);
            self.virtual_start = virtual_start;
            self.pages = pages;
            if self.fail {
                Err(MemoryError::ShootdownFailed)
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn unmap_contract_invalidates_the_exact_root_and_range_before_returning_frames() {
        let root = FrameAddr::new(0x1000).unwrap();
        let frames = FrameRange::new(FrameAddr::new(0x20_000).unwrap(), 3).unwrap();
        let mut backend = TestBackend {
            root,
            mapping: Some(frames),
        };
        let mut tlb = RecordingTlb {
            root: None,
            virtual_start: 0,
            pages: 0,
            fail: false,
        };
        assert_eq!(backend.unmap_region_with_tlb(0x4000, &mut tlb), Ok(frames));
        assert_eq!(tlb.root, Some(root));
        assert_eq!(tlb.virtual_start, 0x4000);
        assert_eq!(tlb.pages, 3);
    }

    #[test]
    fn failed_tlb_invalidation_quarantines_the_unmapped_caller_owned_range() {
        let root = FrameAddr::new(0x1000).unwrap();
        let frames = FrameRange::new(FrameAddr::new(0x20_000).unwrap(), 1).unwrap();
        let mut backend = TestBackend {
            root,
            mapping: Some(frames),
        };
        let mut tlb = RecordingTlb {
            root: None,
            virtual_start: 0,
            pages: 0,
            fail: true,
        };
        assert_eq!(
            backend.unmap_region_with_tlb(0x8000, &mut tlb),
            Err(MemoryError::ShootdownFailed)
        );
        assert_eq!(backend.mapping, None);
        // The original mapping handle remains the caller's quarantine/retry record.
        assert_eq!(frames.start.get(), 0x20_000);
        assert_eq!(tlb.root, Some(root));
    }

    #[test]
    fn physical_addresses_allow_byte_offsets_but_enforce_architectural_limit() {
        assert_eq!(PhysAddr::new(0x2001).unwrap().get(), 0x2001);
        assert_eq!(
            PhysAddr::new(PHYSICAL_ADDRESS_LIMIT),
            Err(MemoryError::AddressOutOfRange)
        );
    }

    #[test]
    fn frame_addresses_require_nonzero_page_alignment() {
        assert_eq!(FrameAddr::new(0x2000).unwrap().get(), 0x2000);
        assert_eq!(FrameAddr::new(0), Err(MemoryError::AddressOutOfRange));
        assert_eq!(FrameAddr::new(0x2001), Err(MemoryError::Misaligned));
    }

    #[test]
    fn frame_ranges_are_nonempty_and_checked() {
        let start = FrameAddr::new(0x1000).unwrap();
        assert_eq!(FrameRange::new(start, 0), Err(MemoryError::ZeroLength));
        assert_eq!(
            FrameRange::new(start, 2).unwrap().end_exclusive().unwrap(),
            0x3000
        );
        let last = FrameAddr::new(PHYSICAL_ADDRESS_LIMIT - PAGE_SIZE).unwrap();
        assert_eq!(
            FrameRange::new(last, 2),
            Err(MemoryError::AddressOutOfRange)
        );
    }

    #[test]
    fn translation_metadata_keeps_effective_permissions_and_leaf_size() {
        let translation = Translation {
            physical: PhysAddr::new(0x20_123).unwrap(),
            page_size: PAGE_SIZE,
            permissions: PagePermissions::USER_RX,
        };
        assert_eq!(translation.physical.get(), 0x20_123);
        assert_eq!(translation.page_size, PAGE_SIZE);
        assert_eq!(translation.permissions, PagePermissions::USER_RX);
    }

    #[test]
    fn permission_contract_rejects_write_execute() {
        assert_eq!(
            PagePermissions::USER_RW.validate(),
            Ok(PagePermissions::USER_RW)
        );
        assert_eq!(
            PagePermissions {
                writable: true,
                executable: true,
                user: true,
            }
            .validate(),
            Err(MemoryError::WriteExecuteViolation)
        );
    }

    #[test]
    fn range_arithmetic_rejects_multiplication_overflow() {
        let start = FrameAddr::new(0x1000).unwrap();
        assert_eq!(
            FrameRange::new(start, u64::MAX),
            Err(MemoryError::AddressOverflow)
        );
    }
}
