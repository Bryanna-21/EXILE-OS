//! Transactional construction of a native user process from a validated ELF64 image.
//!
//! The kernel supplies a page sink backed by its frame allocator and page tables. This module
//! owns the policy-independent loading sequence: validate, populate PT_LOAD pages, construct a
//! non-executable user stack, and publish only after every page is ready. A failed load is
//! discarded through the sink's abort hook; it must never be scheduled.

use crate::elf::{self, ElfError, PAGE_SIZE, PageSink};
use crate::paging::UserWindow;

pub const MAX_STACK_PAGES: u64 = 16;
const PF_R: u32 = 4;
const PF_W: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProcessImage {
    pub entry: u64,
    pub stack_pointer: u64,
    pub stack_start: u64,
    pub stack_pages: u64,
}

/// A transactional page sink. `begin` reserves an unpublished address space; `commit`
/// makes it eligible for scheduler registration. `abort` must reclaim every page and page
/// table allocated since begin. Stack pages are requested as PF_R|PF_W (never executable).
pub trait ProcessSink: PageSink {
    fn begin(&mut self) -> bool;
    fn commit(&mut self, entry: u64, stack_pointer: u64) -> bool;
    fn abort(&mut self);
}

/// Load one static ELF64 process and construct its initial user stack.
///
/// `stack_top` is exclusive and must be 16-byte aligned. The stack range must fit entirely
/// inside `window` and must not overlap any PT_LOAD page. The sink remains unpublished until
/// all image and stack pages have been populated successfully.
pub fn load_process(
    bytes: &[u8],
    window: UserWindow,
    stack_top: u64,
    stack_pages: u64,
    sink: &mut impl ProcessSink,
) -> Result<ProcessImage, ElfError> {
    if !sink.begin() {
        return Err(ElfError::OutOfMemory);
    }

    let result = (|| {
        if stack_pages == 0 || stack_pages > MAX_STACK_PAGES || stack_top % 16 != 0 {
            return Err(ElfError::SegmentAddress);
        }
        let stack_bytes = stack_pages
            .checked_mul(PAGE_SIZE)
            .ok_or(ElfError::AddressOverflow)?;
        let stack_start = stack_top
            .checked_sub(stack_bytes)
            .ok_or(ElfError::SegmentAddress)?;
        if !window.contains(stack_start, stack_bytes) {
            return Err(ElfError::SegmentAddress);
        }

        let image = elf::parse(bytes, window.start, window.end)?;
        if image.image_start < stack_top && stack_start < image.image_end {
            return Err(ElfError::SegmentOverlap);
        }
        let entry = elf::load(bytes, &image, sink)?;

        let mut page = stack_start;
        while page < stack_top {
            let stack = sink
                .map_page(page, PF_R | PF_W)
                .ok_or(ElfError::OutOfMemory)?;
            stack.fill(0);
            page = page
                .checked_add(PAGE_SIZE)
                .ok_or(ElfError::AddressOverflow)?;
        }

        Ok(ProcessImage {
            entry,
            stack_pointer: stack_top,
            stack_start,
            stack_pages,
        })
    })();

    match result {
        Ok(process) if sink.commit(process.entry, process.stack_pointer) => Ok(process),
        Ok(_) => {
            sink.abort();
            Err(ElfError::OutOfMemory)
        }
        Err(error) => {
            sink.abort();
            Err(error)
        }
    }
}
