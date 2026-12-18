//! Maps a virtual address to the kernel region it belongs to. Pure: built from the validated U2
//! segment layout and the U3 stack geometry, never from hardware.
use super::Error;
use crate::u2::layout::{DIRECT_MAP_BASE, DIRECT_MAP_LIMIT, KSTACK_AREA_BASE, KSTACK_AREA_SIZE};
use crate::u2::segments::KernelSegments;
use crate::u3::Geometry;

const PAGE: u64 = 4096;
const LOW_HALF_END: u64 = 0x0000_8000_0000_0000;
const HIGH_HALF_START: u64 = 0xFFFF_8000_0000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// The first page: a null-pointer dereference.
    Null,
    /// Any other low-half address (user space; empty in the kernel template).
    User,
    /// Not a canonical address.
    NonCanonical,
    Text,
    Rodata,
    Data,
    /// The unmapped page below the boot kernel stack.
    BootGuard,
    BootStack,
    /// A U3 stack's guard page.
    StackGuard { slot: usize },
    /// A mapped U3 stack.
    StackBody { slot: usize },
    /// Inside the U3 window but past the last slot.
    StackWindowUnused,
    /// Elsewhere in the reserved kernel-stack area.
    StackArea,
    DirectMap,
    /// A kernel-half address that belongs to no region.
    KernelOther,
}

/// U3 reserves one 2 MiB page-directory window; slots fill its start, the rest is unused.
const WINDOW: u64 = 2 << 20;

#[derive(Debug, Clone, Copy)]
pub struct RegionMap {
    segments: KernelSegments,
    stacks: Option<Geometry>,
}

impl RegionMap {
    /// `stacks` is the U3 geometry when U3 stacks exist in this configuration.
    pub fn new(segments: KernelSegments, stacks: Option<Geometry>) -> Result<Self, Error> {
        if let Some(g) = &stacks {
            // The U3 window must lie inside the area U2 reserved for it.
            let end = g.base().checked_add(g.span()).ok_or(Error::BadObject)?;
            if g.base() < KSTACK_AREA_BASE || end > KSTACK_AREA_BASE + KSTACK_AREA_SIZE {
                return Err(Error::OutsideImage);
            }
        }
        Ok(Self { segments, stacks })
    }

    pub fn segments(&self) -> &KernelSegments {
        &self.segments
    }

    pub fn classify(&self, va: u64) -> Region {
        if va < PAGE {
            return Region::Null;
        }
        if va < LOW_HALF_END {
            return Region::User;
        }
        if va < HIGH_HALF_START {
            return Region::NonCanonical;
        }
        let s = &self.segments;
        let inside = |r: crate::virt_addr::VirtRange| va >= r.start().get() && va < r.end().get();
        if inside(s.text) {
            return Region::Text;
        }
        if inside(s.rodata) {
            return Region::Rodata;
        }
        if inside(s.data) {
            return Region::Data;
        }
        if inside(s.guard) {
            return Region::BootGuard;
        }
        if inside(s.stack) {
            return Region::BootStack;
        }
        if let Some(g) = &self.stacks {
            if va >= g.base() && va < g.base() + WINDOW {
                let slot_bytes = g.stack_bytes() + PAGE;
                let off = va - g.base();
                let slot = (off / slot_bytes) as usize;
                if slot >= g.slots() || off >= g.span() {
                    return Region::StackWindowUnused;
                }
                return if off % slot_bytes < PAGE {
                    Region::StackGuard { slot }
                } else {
                    Region::StackBody { slot }
                };
            }
        }
        if va >= KSTACK_AREA_BASE && va < KSTACK_AREA_BASE + KSTACK_AREA_SIZE {
            return Region::StackArea;
        }
        if va >= DIRECT_MAP_BASE && va < DIRECT_MAP_BASE + DIRECT_MAP_LIMIT {
            return Region::DirectMap;
        }
        Region::KernelOther
    }

    /// First address of the guard page that `region` names, if it is a guard.
    pub fn guard_range(&self, region: Region) -> Option<(u64, u64)> {
        match region {
            Region::BootGuard => {
                let g = self.segments.guard;
                Some((g.start().get(), g.end().get()))
            }
            Region::StackGuard { slot } => {
                let geo = self.stacks.as_ref()?;
                let start = geo.base() + slot as u64 * (geo.stack_bytes() + PAGE);
                Some((start, start + PAGE))
            }
            _ => None,
        }
    }
}
