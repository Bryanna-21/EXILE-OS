//! A1 validation of the boot handoff against a described kernel image.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Two sources exist in EUK today and A1 preserves both exactly as they are:
//!
//!   * BootInfo v1 (UEFI path): reuses `BootInfo::validate` and
//!     `boot_foundation::ValidatedBoot::validate` unchanged, then cross-checks the
//!     kernel range, entry point and the other physical objects against the
//!     image descriptor.
//!   * Multiboot v1 (default path): there is NO BootInfo on this path, and A1 does
//!     not invent one. The caller supplies the three values the Multiboot path
//!     already knows (linker-symbol kernel bounds and the ELF entry) as a
//!     `MultibootHandoff`, which is validated on its own.
//!
//! Nothing here dereferences a physical address: only integers are compared.
//! The kernel's memory map is NOT required to mark the kernel range reserved
//! (the existing Multiboot path reserves it explicitly in `kernel_main`), so A1
//! does not reject a map that lists it as usable.

use crate::boot_foundation::{Error as BootError, ValidatedBoot};
use crate::bootinfo::{
    BootInfo, BootInfoError, FLAG_ACPI_RSDP, FLAG_FRAMEBUFFER, MEM_REGION_SIZE, MemRegion,
};
use crate::memmap_norm::Interval;

use super::error::{BootTrustError, Result};
use super::image::ImageDescriptor;
use super::validation::{
    PAGE_SIZE, range_within, ranges_overlap, validate_alignment, validate_entry_point,
    validate_range,
};

/// Kernel bounds and entry on the Multiboot path. Not a BootInfo; never converted into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultibootHandoff {
    pub kernel_start: u64,
    pub kernel_end: u64,
    pub entry: u64,
}

fn map_boot_error(e: BootError) -> BootTrustError {
    match e {
        BootError::BootInfo(BootInfoError::RangeOverflow)
        | BootError::Regions(BootInfoError::RangeOverflow) => BootTrustError::AddressOverflow,
        _ => BootTrustError::InvalidHandoff,
    }
}

/// Range helper: overflow stays an overflow, every other range defect is an invalid handoff.
fn handoff_range(start: u64, size: u64) -> Result<(u64, u64)> {
    validate_range(start, size).map_err(|e| match e {
        BootTrustError::AddressOverflow => BootTrustError::AddressOverflow,
        _ => BootTrustError::InvalidHandoff,
    })
}

fn check_kernel_bounds(
    kernel_start: u64,
    kernel_end: u64,
    entry: u64,
    image: &ImageDescriptor,
) -> Result<(u64, u64)> {
    image.revalidate()?;
    validate_alignment(kernel_start, PAGE_SIZE).map_err(|_| BootTrustError::InvalidHandoff)?;
    validate_alignment(kernel_end, PAGE_SIZE).map_err(|_| BootTrustError::InvalidHandoff)?;
    let size = kernel_end
        .checked_sub(kernel_start)
        .ok_or(BootTrustError::InvalidHandoff)?;
    let kernel = handoff_range(kernel_start, size)?;
    if !range_within((image.load_addr(), image.load_end()), kernel) {
        return Err(BootTrustError::InvalidHandoff);
    }
    if entry != image.entry() {
        return Err(BootTrustError::InvalidHandoff);
    }
    validate_entry_point(entry, image.exec_start(), image.exec_end())
        .map_err(|_| BootTrustError::InvalidHandoff)?;
    Ok(kernel)
}

/// Validates a Multiboot-path handoff against the image descriptor.
pub fn validate_multiboot_handoff(
    handoff: &MultibootHandoff,
    image: &ImageDescriptor,
) -> Result<()> {
    check_kernel_bounds(
        handoff.kernel_start,
        handoff.kernel_end,
        handoff.entry,
        image,
    )
    .map(|_| ())
}

/// Builds the existing `ValidatedBoot` (which runs `BootInfo::validate`, the
/// region checks and the memory-map normaliser) and then checks it against the image.
pub fn validate_bootinfo_handoff(
    info: &BootInfo,
    regions: &[MemRegion],
    scratch: &mut [Interval],
    image: &ImageDescriptor,
) -> Result<()> {
    let boot = ValidatedBoot::validate(info, regions, scratch).map_err(map_boot_error)?;
    check_against_boot(&boot, image)
}

/// Cross-checks an already validated boot against the image descriptor.
pub fn check_against_boot(boot: &ValidatedBoot<'_>, image: &ImageDescriptor) -> Result<()> {
    let info = boot.info;
    // Re-run the existing validation: a `ValidatedBoot` is trusted, but this is cheap.
    info.validate().map_err(|e| match e {
        BootInfoError::RangeOverflow => BootTrustError::AddressOverflow,
        _ => BootTrustError::InvalidHandoff,
    })?;

    let kernel = check_kernel_bounds(
        info.kernel_phys_start,
        info.kernel_phys_end,
        info.kernel_entry,
        image,
    )?;

    // Other physical objects the loader reported must not overlap the kernel image.
    let array_bytes = info
        .memmap_count
        .checked_mul(MEM_REGION_SIZE as u64)
        .ok_or(BootTrustError::AddressOverflow)?;
    let memmap = handoff_range(info.memmap_paddr, array_bytes)?;
    if ranges_overlap(kernel, memmap) {
        return Err(BootTrustError::InvalidHandoff);
    }
    if info.flags & FLAG_FRAMEBUFFER != 0 {
        let fb = handoff_range(info.framebuffer_paddr, info.framebuffer_size)?;
        if ranges_overlap(kernel, fb) {
            return Err(BootTrustError::InvalidHandoff);
        }
    }
    if info.flags & FLAG_ACPI_RSDP != 0 && info.rsdp_paddr >= kernel.0 && info.rsdp_paddr < kernel.1
    {
        return Err(BootTrustError::InvalidHandoff);
    }
    Ok(())
}
