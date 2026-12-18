//! UEFI handoff reader: turns the loader's physical BootInfo v1 objects into the bounded,
//! already-read slices that `boot_foundation::ValidatedBoot` requires.
//! SPDX-License-Identifier: Apache-2.0
//!
//! `boot_foundation` deliberately performs no raw-pointer access ("the loader adapter owns the
//! bounded physical read"). This module is that adapter. It reads only through the `PhysRead`
//! trait (hardware: the bootstrap identity map; tests: a byte vector), checks every address and
//! length with checked arithmetic before reading, and never trusts a field it has not bounded.
//! It does not validate BootInfo semantics itself: that remains `BootInfo::validate` and
//! `ValidatedBoot::validate`. It adds only what those cannot know: where the objects live and
//! whether the kernel the loader described is the kernel that is actually running.
use crate::bootinfo::{BootInfo, MAX_REGIONS, MEM_REGION_SIZE, MemRegion, SIZE};

/// Value the loader passes in RSI next to the BootInfo address in RDI (the BootInfo magic).
pub const HANDOFF_MAGIC: u64 = crate::bootinfo::MAGIC as u64;

pub trait PhysRead {
    /// Copies `dst.len()` bytes from physical `addr`. Must fail, never fault, when the range is
    /// not readable.
    fn read(&self, addr: u64, dst: &mut [u8]) -> Result<(), ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UefiError {
    NullInfo,
    MisalignedInfo,
    InfoOutOfRange,
    ReadFailed,
    CountOutOfRange,
    MapAddress,
    MapOutOfRange,
    OverlappingObjects,
    KernelBounds,
    KernelEntry,
}

impl UefiError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NullInfo => "uefi boot info address is null",
            Self::MisalignedInfo => "uefi boot info address misaligned",
            Self::InfoOutOfRange => "uefi boot info outside the identity map",
            Self::ReadFailed => "uefi handoff read failed",
            Self::CountOutOfRange => "uefi memory map count out of range",
            Self::MapAddress => "uefi memory map address invalid",
            Self::MapOutOfRange => "uefi memory map outside the identity map",
            Self::OverlappingObjects => "uefi boot info and memory map overlap",
            Self::KernelBounds => "uefi kernel bounds do not match the running image",
            Self::KernelEntry => "uefi kernel entry does not match the running image",
        }
    }
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

/// Field-by-field little-endian decode of the 88-byte header (no transmute, no alignment need).
pub fn decode_boot_info(b: &[u8; SIZE]) -> BootInfo {
    BootInfo {
        magic: u32_at(b, 0),
        version: u32_at(b, 4),
        total_size: u32_at(b, 8),
        arch: u32_at(b, 12),
        flags: u32_at(b, 16),
        memmap_paddr: u64_at(b, 24),
        memmap_count: u64_at(b, 32),
        kernel_phys_start: u64_at(b, 40),
        kernel_phys_end: u64_at(b, 48),
        kernel_entry: u64_at(b, 56),
        framebuffer_paddr: u64_at(b, 64),
        framebuffer_size: u64_at(b, 72),
        rsdp_paddr: u64_at(b, 80),
    }
}

pub fn decode_region(b: &[u8; MEM_REGION_SIZE]) -> MemRegion {
    MemRegion {
        start: u64_at(b, 0),
        size: u64_at(b, 8),
        kind: u32_at(b, 16),
        _pad: u32_at(b, 20),
    }
}

/// Reads BootInfo at `info_paddr` and its region array into `regions`; returns the header and the
/// number of regions copied. `limit` is the exclusive top of memory the kernel may read (its
/// bootstrap identity map). Does NOT claim the contents are valid.
pub fn read_handoff<R: PhysRead>(
    reader: &R,
    info_paddr: u64,
    limit: u64,
    regions: &mut [MemRegion],
) -> Result<(BootInfo, usize), UefiError> {
    if info_paddr == 0 {
        return Err(UefiError::NullInfo);
    }
    if info_paddr % 8 != 0 {
        return Err(UefiError::MisalignedInfo);
    }
    let info_end = match info_paddr.checked_add(SIZE as u64) {
        Some(end) if end <= limit => end,
        _ => return Err(UefiError::InfoOutOfRange),
    };
    let mut raw = [0u8; SIZE];
    reader.read(info_paddr, &mut raw).map_err(|_| UefiError::ReadFailed)?;
    let info = decode_boot_info(&raw);

    let count = info.memmap_count;
    if count == 0 || count > MAX_REGIONS || count > regions.len() as u64 {
        return Err(UefiError::CountOutOfRange);
    }
    let count = count as usize;
    if info.memmap_paddr == 0 || info.memmap_paddr % 8 != 0 {
        return Err(UefiError::MapAddress);
    }
    let bytes = (count * MEM_REGION_SIZE) as u64; // count <= 256, cannot overflow
    let map_end = match info.memmap_paddr.checked_add(bytes) {
        Some(end) if end <= limit => end,
        _ => return Err(UefiError::MapOutOfRange),
    };
    if info_paddr < map_end && info.memmap_paddr < info_end {
        return Err(UefiError::OverlappingObjects);
    }
    for (i, slot) in regions.iter_mut().take(count).enumerate() {
        let mut e = [0u8; MEM_REGION_SIZE];
        reader
            .read(info.memmap_paddr + (i * MEM_REGION_SIZE) as u64, &mut e)
            .map_err(|_| UefiError::ReadFailed)?;
        *slot = decode_region(&e);
    }
    Ok((info, count))
}

/// The loader's description of the kernel must equal the image that is executing: same physical
/// bounds as the linker symbols, and an entry inside that image equal to this adapter's entry.
pub fn check_kernel(
    info: &BootInfo,
    kernel_start: u64,
    kernel_end: u64,
    entry: u64,
) -> Result<(), UefiError> {
    if info.kernel_phys_start != kernel_start || info.kernel_phys_end != kernel_end {
        return Err(UefiError::KernelBounds);
    }
    if info.kernel_entry != entry || entry < kernel_start || entry >= kernel_end {
        return Err(UefiError::KernelEntry);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootinfo::{ARCH_X86_64, FLAG_ACPI_RSDP, MAGIC, VERSION};
    use crate::boot_foundation::ValidatedBoot;
    use crate::memmap_norm::{Interval, MAX_OUT};

    struct Mem {
        base: u64,
        data: Vec<u8>,
    }
    impl PhysRead for Mem {
        fn read(&self, addr: u64, dst: &mut [u8]) -> Result<(), ()> {
            let s = addr.checked_sub(self.base).ok_or(())? as usize;
            let e = s.checked_add(dst.len()).ok_or(())?;
            dst.copy_from_slice(self.data.get(s..e).ok_or(())?);
            Ok(())
        }
    }

    const BASE: u64 = 0x20_0000;
    const KS: u64 = 0x10_0000;
    const KE: u64 = 0x14_0000;
    const ENTRY: u64 = 0x10_3000;

    fn put32(d: &mut [u8], o: usize, v: u32) {
        d[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn put64(d: &mut [u8], o: usize, v: u64) {
        d[o..o + 8].copy_from_slice(&v.to_le_bytes());
    }

    /// BootInfo at BASE, region array at BASE + 0x1000, exactly as the loader lays them out.
    fn handoff(regions: &[(u64, u64, u32)]) -> Mem {
        let mut d = vec![0u8; 0x4000];
        put32(&mut d, 0, MAGIC);
        put32(&mut d, 4, VERSION);
        put32(&mut d, 8, (SIZE + regions.len() * MEM_REGION_SIZE) as u32);
        put32(&mut d, 12, ARCH_X86_64);
        put32(&mut d, 16, FLAG_ACPI_RSDP);
        put64(&mut d, 24, BASE + 0x1000);
        put64(&mut d, 32, regions.len() as u64);
        put64(&mut d, 40, KS);
        put64(&mut d, 48, KE);
        put64(&mut d, 56, ENTRY);
        put64(&mut d, 80, 0xE_0000);
        for (i, (s, z, k)) in regions.iter().enumerate() {
            let o = 0x1000 + i * MEM_REGION_SIZE;
            put64(&mut d, o, *s);
            put64(&mut d, o + 8, *z);
            put32(&mut d, o + 16, *k);
        }
        Mem { base: BASE, data: d }
    }

    const MAP: &[(u64, u64, u32)] = &[
        (0, 0xA0000, 1),
        (0x10_0000, 0x4_0000, 2),         // kernel image, reported reserved by the loader
        (0x14_0000, 0x1EC_0000, 1),       // rest of the first 32 MiB
        (BASE, 0x4000, 2),                // handoff storage
        (0x7FE_0000, 0x2_0000, 4),        // ACPI NVS
    ];

    fn zero() -> [MemRegion; 256] {
        [MemRegion { start: 0, size: 0, kind: 0, _pad: 0 }; 256]
    }

    #[test]
    fn reads_the_header_and_every_region() {
        let m = handoff(MAP);
        let mut r = zero();
        let (info, n) = read_handoff(&m, BASE, 1 << 30, &mut r).unwrap();
        assert_eq!(n, MAP.len());
        assert_eq!(info.kernel_entry, ENTRY);
        assert_eq!(r[1], MemRegion { start: 0x10_0000, size: 0x4_0000, kind: 2, _pad: 0 });
        assert_eq!(r[4].kind, 4);
    }

    #[test]
    fn the_result_passes_the_existing_boot_foundation_boundary() {
        let m = handoff(MAP);
        let mut r = zero();
        let (info, n) = read_handoff(&m, BASE, 1 << 30, &mut r).unwrap();
        let mut out = [Interval::EMPTY; MAX_OUT];
        let boot = ValidatedBoot::validate(&info, &r[..n], &mut out).unwrap();
        let usable: Vec<_> = boot.usable_ranges().map(|x| (x.start(), x.end())).collect();
        // The loader's own handoff storage (kind 2) must never become usable, even though the
        // surrounding region is.
        assert_eq!(usable, vec![(0, 0xA0000), (0x14_0000, BASE), (BASE + 0x4000, 0x200_0000)]);
        check_kernel(&info, KS, KE, ENTRY).unwrap();
    }

    #[test]
    fn rejects_bad_info_addresses() {
        let m = handoff(MAP);
        let mut r = zero();
        assert_eq!(read_handoff(&m, 0, 1 << 30, &mut r), Err(UefiError::NullInfo));
        assert_eq!(read_handoff(&m, BASE + 4, 1 << 30, &mut r), Err(UefiError::MisalignedInfo));
        assert_eq!(read_handoff(&m, (1 << 30) - 8, 1 << 30, &mut r), Err(UefiError::InfoOutOfRange));
        assert_eq!(read_handoff(&m, u64::MAX - 7, 1 << 30, &mut r), Err(UefiError::InfoOutOfRange));
        assert_eq!(read_handoff(&m, 0x1000, 1 << 30, &mut r), Err(UefiError::ReadFailed));
    }

    #[test]
    fn rejects_bad_counts_and_map_locations() {
        let mut r = zero();
        for count in [0u64, 257, u64::MAX] {
            let mut m = handoff(MAP);
            put64(&mut m.data, 32, count);
            assert_eq!(read_handoff(&m, BASE, 1 << 30, &mut r), Err(UefiError::CountOutOfRange));
        }
        let mut m = handoff(MAP);
        put64(&mut m.data, 24, 0);
        assert_eq!(read_handoff(&m, BASE, 1 << 30, &mut r), Err(UefiError::MapAddress));
        put64(&mut m.data, 24, BASE + 0x1004);
        assert_eq!(read_handoff(&m, BASE, 1 << 30, &mut r), Err(UefiError::MapAddress));
        put64(&mut m.data, 24, (1 << 30) - 16);
        assert_eq!(read_handoff(&m, BASE, 1 << 30, &mut r), Err(UefiError::MapOutOfRange));
        put64(&mut m.data, 24, u64::MAX - 7);
        assert_eq!(read_handoff(&m, BASE, 1 << 30, &mut r), Err(UefiError::MapOutOfRange));
        let mut overlap = handoff(MAP);
        put64(&mut overlap.data, 24, BASE + 80);
        assert_eq!(
            read_handoff(&overlap, BASE, 1 << 30, &mut r),
            Err(UefiError::OverlappingObjects)
        );
        let mut small = [MemRegion { start: 0, size: 0, kind: 0, _pad: 0 }; 2];
        let m = handoff(MAP);
        assert_eq!(read_handoff(&m, BASE, 1 << 30, &mut small), Err(UefiError::CountOutOfRange));
    }

    #[test]
    fn a_corrupt_header_is_caught_by_the_existing_validator_not_accepted() {
        let mut r = zero();
        for (off, val) in [(0usize, 0u32), (4, 2), (8, 0x1234), (12, 9), (16, 0x80)] {
            let mut m = handoff(MAP);
            put32(&mut m.data, off, val);
            let (info, n) = read_handoff(&m, BASE, 1 << 30, &mut r).unwrap();
            let mut out = [Interval::EMPTY; MAX_OUT];
            assert!(ValidatedBoot::validate(&info, &r[..n], &mut out).is_err(), "offset {off}");
        }
    }

    #[test]
    fn kernel_identity_must_match_the_running_image() {
        let m = handoff(MAP);
        let mut r = zero();
        let (info, _) = read_handoff(&m, BASE, 1 << 30, &mut r).unwrap();
        assert_eq!(check_kernel(&info, KS + 0x1000, KE, ENTRY), Err(UefiError::KernelBounds));
        assert_eq!(check_kernel(&info, KS, KE + 0x1000, ENTRY), Err(UefiError::KernelBounds));
        assert_eq!(check_kernel(&info, KS, KE, ENTRY + 16), Err(UefiError::KernelEntry));
    }

    #[test]
    fn handoff_magic_is_the_bootinfo_magic() {
        assert_eq!(HANDOFF_MAGIC, 0x424B_5545);
    }
}
