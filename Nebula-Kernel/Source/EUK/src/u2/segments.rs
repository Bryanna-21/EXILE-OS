//! Kernel segment discovery from linker symbols (U2).
//!
//! `linker_high.ld` exports the virtual bounds of every high-half section and the physical
//! (load) bounds of the whole image. `KernelSegments::from_symbols` validates them before any
//! page-table entry is built: alignment, ordering, containment in the image window, the stack
//! guard page, and physical = virtual - `KERNEL_IMAGE_BASE`.
use super::layout::{image_virt_to_phys, image_window, KERNEL_IMAGE_BASE};
use super::ranges::{kernel_span, page_aligned, PAGE};
use super::Error;
use crate::virt_addr::VirtRange;

/// Minimum kernel stack: 16 KiB.
pub const MIN_STACK_BYTES: u64 = 4 * PAGE;

/// Raw, unvalidated linker values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawSymbols {
    pub text_start: u64,
    pub text_end: u64,
    pub rodata_start: u64,
    pub rodata_end: u64,
    pub data_start: u64,
    pub guard_start: u64,
    pub stack_bottom: u64,
    pub stack_top: u64,
    /// Physical load address of the first byte of the image (low boot part included).
    pub phys_start: u64,
    /// Physical end of the image (exclusive, page aligned).
    pub phys_end: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelSegments {
    pub text: VirtRange,
    pub rodata: VirtRange,
    /// `.data` and `.bss` up to (excluding) the guard page.
    pub data: VirtRange,
    /// The single unmapped page directly below the stack.
    pub guard: VirtRange,
    pub stack: VirtRange,
    pub phys_start: u64,
    pub phys_end: u64,
}

impl KernelSegments {
    pub fn from_symbols(s: &RawSymbols) -> Result<Self, Error> {
        for v in [
            s.text_start, s.text_end, s.rodata_start, s.rodata_end, s.data_start, s.guard_start,
            s.stack_bottom, s.stack_top, s.phys_start, s.phys_end,
        ] {
            if !page_aligned(v) {
                return Err(Error::SegmentUnaligned);
            }
        }
        let window = image_window()?;
        let text = kernel_span(s.text_start, s.text_end).map_err(seg_err)?;
        let rodata = kernel_span(s.rodata_start, s.rodata_end).map_err(seg_err)?;
        let data = kernel_span(s.data_start, s.guard_start).map_err(seg_err)?;
        let guard = kernel_span(s.guard_start, s.guard_start.checked_add(PAGE).ok_or(Error::Overflow)?)?;
        let stack = kernel_span(s.stack_bottom, s.stack_top).map_err(seg_err)?;
        for r in [text, rodata, data, guard, stack] {
            if r.start().get() < window.start().get() || r.end().get() > window.end().get() {
                return Err(Error::SegmentOutsideImage);
            }
        }
        // Strict ascending, disjoint order: text < rodata < data < guard < stack.
        let order = [text, rodata, data, guard, stack];
        for w in order.windows(2) {
            if w[0].end().get() > w[1].start().get() {
                return Err(Error::SegmentOrder);
            }
        }
        // The guard page must sit immediately below the stack bottom.
        if guard.end().get() != stack.start().get() {
            return Err(Error::GuardMissing);
        }
        if stack.len() < MIN_STACK_BYTES || stack.end().get() % 16 != 0 {
            return Err(Error::StackTooSmall);
        }
        // Physical placement: the high part of the image is loaded at virt - BASE.
        let phys_text = image_virt_to_phys(text.start().get())?;
        let phys_top = image_virt_to_phys(stack.end().get().checked_sub(1).ok_or(Error::Overflow)?)? + 1;
        if s.phys_start == 0 || s.phys_start > phys_text || s.phys_end != phys_top {
            return Err(Error::SegmentPhysMismatch);
        }
        if s.phys_end > super::ranges::PHYS_LIMIT {
            return Err(Error::PhysTooWide);
        }
        Ok(Self { text, rodata, data, guard, stack, phys_start: s.phys_start, phys_end: s.phys_end })
    }

    /// Physical address backing a virtual address inside the high image.
    pub fn phys_of(&self, virt: u64) -> Result<u64, Error> {
        image_virt_to_phys(virt)
    }

    pub fn stack_top(&self) -> u64 {
        self.stack.end().get()
    }

    /// True when `a` belongs to any mapped (non-guard) kernel segment.
    pub fn is_mapped_segment_addr(&self, a: u64) -> bool {
        [self.text, self.rodata, self.data, self.stack]
            .iter()
            .any(|r| r.start().get() <= a && a < r.end().get())
    }
}

fn seg_err(e: Error) -> Error {
    match e {
        Error::Empty | Error::Inverted => Error::SegmentOrder,
        other => other,
    }
}

#[cfg(not(test))]
unsafe extern "C" {
    static __hh_text_start: u8;
    static __hh_text_end: u8;
    static __hh_rodata_start: u8;
    static __hh_rodata_end: u8;
    static __hh_data_start: u8;
    static __hh_guard_start: u8;
    static __hh_stack_bottom: u8;
    static __hh_stack_top: u8;
    static __hh_phys_start: u8;
    static __hh_phys_end: u8;
}

/// Reads the linker symbols of the running high-half image.
#[cfg(not(test))]
pub fn read_linker_symbols() -> RawSymbols {
    macro_rules! sym {
        ($s:ident) => {
            core::ptr::addr_of!($s) as usize as u64
        };
    }
    RawSymbols {
        text_start: sym!(__hh_text_start),
        text_end: sym!(__hh_text_end),
        rodata_start: sym!(__hh_rodata_start),
        rodata_end: sym!(__hh_rodata_end),
        data_start: sym!(__hh_data_start),
        guard_start: sym!(__hh_guard_start),
        stack_bottom: sym!(__hh_stack_bottom),
        stack_top: sym!(__hh_stack_top),
        phys_start: sym!(__hh_phys_start),
        phys_end: sym!(__hh_phys_end),
    }
}

pub const _BASE_CHECK: () = assert!(KERNEL_IMAGE_BASE == 0xFFFF_FFFF_8000_0000);
