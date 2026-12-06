//! Canonical high-half kernel virtual-address layout (U2). See docs/U2_MEMORY_LAYOUT.md.
//!
//! ```text
//! 0x0000_0000_0000_1000 .. 0x0000_7FFF_FFFF_F000   user space (D5 USER_START..USER_END)
//! 0x0000_0000_0000_0000 .. identity window         TRANSITIONAL, supervisor-only, not shared
//! 0xFFFF_8800_0000_0000 .. +512 GiB                physical direct map (PML4 slot 272)
//! 0xFFFF_8F00_0000_0000 .. +256 GiB                 reserved for future kernel stacks/heap
//! 0xFFFF_FFFF_8000_0000 .. +1 GiB                  kernel image window (PML4 slot 511)
//! ```
//! Kernel image: VMA = `KERNEL_IMAGE_BASE + physical`, so the linker's load addresses and the
//! virtual addresses differ by the constant `KERNEL_IMAGE_BASE`.
use super::ranges::{kernel_span, PAGE};
use super::Error;
use crate::virt_addr::VirtRange;

/// Start of the kernel image window (-2 GiB). `virt = KERNEL_IMAGE_BASE + phys`.
pub const KERNEL_IMAGE_BASE: u64 = 0xFFFF_FFFF_8000_0000;
/// The bootstrap alias and the linker only guarantee 16 MiB (`ASSERT(. < 16M)`).
pub const KERNEL_IMAGE_WINDOW: u64 = 16 * 1024 * 1024;
pub const DIRECT_MAP_BASE: u64 = 0xFFFF_8800_0000_0000;
/// Physical memory the direct map may cover: the same 1 GiB the early allocator manages.
pub const DIRECT_MAP_LIMIT: u64 = 1 << 30;
pub const KSTACK_AREA_BASE: u64 = 0xFFFF_8F00_0000_0000;
pub const KSTACK_AREA_SIZE: u64 = 1 << 38;

pub const PML4_SLOT_DIRECT_MAP: usize = 272;
pub const PML4_SLOT_KERNEL_IMAGE: usize = 511;
pub const KERNEL_HALF_FIRST_SLOT: usize = 256;

/// Size covered by one PML4 slot (512 GiB).
pub const PML4_SLOT_SPAN: u64 = 1 << 39;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    KernelImage,
    DirectMap,
    KernelStacks,
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutRegion {
    pub name: &'static str,
    pub kind: Kind,
    pub start: u64,
    pub end: u64,
}

pub const REGIONS: [LayoutRegion; 3] = [
    LayoutRegion {
        name: "direct-map",
        kind: Kind::DirectMap,
        start: DIRECT_MAP_BASE,
        end: DIRECT_MAP_BASE + DIRECT_MAP_LIMIT,
    },
    LayoutRegion {
        name: "kernel-stacks",
        kind: Kind::KernelStacks,
        start: KSTACK_AREA_BASE,
        end: KSTACK_AREA_BASE + KSTACK_AREA_SIZE,
    },
    LayoutRegion {
        name: "kernel-image",
        kind: Kind::KernelImage,
        start: KERNEL_IMAGE_BASE,
        end: KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW,
    },
];

pub const fn pml4_slot(virt: u64) -> usize {
    ((virt >> 39) & 0x1ff) as usize
}

/// Checks that the layout is canonical, kernel-half, ordered, disjoint and that each region
/// lives in its own PML4 slot (so slots can be shared between address spaces independently).
pub fn validate() -> Result<(), Error> {
    let mut prev_end = 0u64;
    let mut prev_slot = 0usize;
    for (i, r) in REGIONS.iter().enumerate() {
        kernel_span(r.start, r.end)?;
        if i > 0 && r.start < prev_end {
            return Err(if r.start < REGIONS[i - 1].start { Error::LayoutOrder } else { Error::LayoutOverlap });
        }
        let first = pml4_slot(r.start);
        let last = pml4_slot(r.end - 1);
        if first != last {
            return Err(Error::LayoutOverlap);
        }
        if i > 0 && first == prev_slot {
            return Err(Error::LayoutOverlap);
        }
        prev_end = r.end;
        prev_slot = first;
    }
    if pml4_slot(DIRECT_MAP_BASE) != PML4_SLOT_DIRECT_MAP || pml4_slot(KERNEL_IMAGE_BASE) != PML4_SLOT_KERNEL_IMAGE {
        return Err(Error::LayoutOrder);
    }
    Ok(())
}

/// Virtual address of a kernel-image physical address.
pub fn image_phys_to_virt(phys: u64) -> Result<u64, Error> {
    if phys >= KERNEL_IMAGE_WINDOW {
        return Err(Error::SegmentOutsideImage);
    }
    Ok(KERNEL_IMAGE_BASE + phys)
}

/// Physical address of a kernel-image virtual address.
pub fn image_virt_to_phys(virt: u64) -> Result<u64, Error> {
    let off = virt.checked_sub(KERNEL_IMAGE_BASE).ok_or(Error::SegmentOutsideImage)?;
    if off >= KERNEL_IMAGE_WINDOW {
        return Err(Error::SegmentOutsideImage);
    }
    Ok(off)
}

pub fn image_window() -> Result<VirtRange, Error> {
    kernel_span(KERNEL_IMAGE_BASE, KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW)
}

pub const _PAGE_CHECK: () = assert!(PAGE == 4096);
