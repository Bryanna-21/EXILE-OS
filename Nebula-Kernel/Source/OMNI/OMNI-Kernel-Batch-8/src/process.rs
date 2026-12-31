//! Transactional construction of a native user process from a validated ELF64 image.
//!
//! The kernel supplies a page sink backed by its frame allocator and page tables. This module
//! owns the policy-independent loading sequence: validate, populate PT_LOAD pages, construct a
//! non-executable user stack, and publish only after every page is ready. A failed load is
//! discarded through the sink's abort hook; it must never be scheduled.

use crate::elf::{self, ElfError, PAGE_SIZE, PageSink};
use crate::paging::UserWindow;

pub const MAX_STACK_PAGES: u64 = 16;
pub const MAX_MODULE_NAME: usize = 64;

/// Accept a bounded Multiboot module identifier, not a path or arbitrary user string.
pub fn valid_module_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= MAX_MODULE_NAME
        && name != b"."
        && name != b".."
        && name
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.'))
}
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
pub const MAX_PROCESS_ARGUMENTS: usize = 16;
pub const MAX_PROCESS_ENVIRONMENT: usize = 16;
pub const MAX_PROCESS_STRING: usize = 128;
pub const MAX_PROCESS_STRINGS_BYTES: usize = 1024;
const INITIAL_STACK_IMAGE_BYTES: usize = 2048;

/// Calculate the deterministic initial RSP for a bounded argv/envp pair before mapping pages.
pub fn initial_stack_pointer(
    stack_top: u64,
    args: &[&[u8]],
    env: &[&[u8]],
) -> Result<u64, ElfError> {
    if stack_top % 16 != 0
        || args.len() > MAX_PROCESS_ARGUMENTS
        || env.len() > MAX_PROCESS_ENVIRONMENT
    {
        return Err(ElfError::SegmentAddress);
    }
    let mut total = 0usize;
    for value in args.iter().chain(env.iter()) {
        if value.len() > MAX_PROCESS_STRING || value.contains(&0) {
            return Err(ElfError::SegmentAddress);
        }
        total = total
            .checked_add(value.len() + 1)
            .ok_or(ElfError::AddressOverflow)?;
    }
    if total > MAX_PROCESS_STRINGS_BYTES {
        return Err(ElfError::SegmentAddress);
    }
    if env.iter().any(|value| {
        value
            .iter()
            .position(|byte| *byte == b'=')
            .is_none_or(|index| index == 0)
    }) {
        return Err(ElfError::SegmentAddress);
    }
    let cursor = INITIAL_STACK_IMAGE_BYTES
        .checked_sub(total)
        .ok_or(ElfError::SegmentAddress)?;
    let entries = args
        .len()
        .checked_add(env.len())
        .and_then(|count| count.checked_add(5))
        .ok_or(ElfError::AddressOverflow)?;
    let table_bytes = entries.checked_mul(8).ok_or(ElfError::AddressOverflow)?;
    let table_start = cursor
        .checked_sub(table_bytes)
        .ok_or(ElfError::SegmentAddress)?
        & !15usize;
    stack_top
        .checked_sub((INITIAL_STACK_IMAGE_BYTES - table_start) as u64)
        .ok_or(ElfError::AddressOverflow)
}

/// Build a conventional x86-64 process-entry stack containing argc, argv, envp and AT_NULL.
/// Strings are copied into the stack image before any page is published to the scheduler.
fn build_initial_stack(
    stack_top: u64,
    stack_start: u64,
    window: UserWindow,
    args: &[&[u8]],
    env: &[&[u8]],
    sink: &mut impl ProcessSink,
) -> Result<u64, ElfError> {
    if args.len() > MAX_PROCESS_ARGUMENTS || env.len() > MAX_PROCESS_ENVIRONMENT {
        return Err(ElfError::SegmentAddress);
    }
    let mut total = 0usize;
    for value in args.iter().chain(env.iter()) {
        if value.len() > MAX_PROCESS_STRING || value.contains(&0) {
            return Err(ElfError::SegmentAddress);
        }
        total = total
            .checked_add(value.len() + 1)
            .ok_or(ElfError::AddressOverflow)?;
    }
    if total > MAX_PROCESS_STRINGS_BYTES
        || env.iter().any(|value| {
            value
                .iter()
                .position(|byte| *byte == b'=')
                .is_none_or(|index| index == 0)
        })
    {
        return Err(ElfError::SegmentAddress);
    }

    let mut image = [0u8; INITIAL_STACK_IMAGE_BYTES];
    let mut cursor = INITIAL_STACK_IMAGE_BYTES;
    let mut arg_ptrs = [0u64; MAX_PROCESS_ARGUMENTS];
    let mut env_ptrs = [0u64; MAX_PROCESS_ENVIRONMENT];

    for (index, value) in args.iter().enumerate().rev() {
        cursor = cursor
            .checked_sub(value.len() + 1)
            .ok_or(ElfError::SegmentAddress)?;
        image[cursor..cursor + value.len()].copy_from_slice(value);
        let address = stack_top
            .checked_sub((INITIAL_STACK_IMAGE_BYTES - cursor) as u64)
            .ok_or(ElfError::AddressOverflow)?;
        arg_ptrs[index] = address;
    }
    for (index, value) in env.iter().enumerate().rev() {
        cursor = cursor
            .checked_sub(value.len() + 1)
            .ok_or(ElfError::SegmentAddress)?;
        image[cursor..cursor + value.len()].copy_from_slice(value);
        let address = stack_top
            .checked_sub((INITIAL_STACK_IMAGE_BYTES - cursor) as u64)
            .ok_or(ElfError::AddressOverflow)?;
        env_ptrs[index] = address;
    }

    let entries = 1usize
        .checked_add(args.len())
        .and_then(|n| n.checked_add(1))
        .and_then(|n| n.checked_add(env.len()))
        .and_then(|n| n.checked_add(3))
        .ok_or(ElfError::AddressOverflow)?;
    let table_bytes = entries.checked_mul(8).ok_or(ElfError::AddressOverflow)?;
    let table_start = cursor
        .checked_sub(table_bytes)
        .ok_or(ElfError::SegmentAddress)?
        & !15usize;
    let stack_pointer = stack_top
        .checked_sub((INITIAL_STACK_IMAGE_BYTES - table_start) as u64)
        .ok_or(ElfError::AddressOverflow)?;
    if stack_pointer < stack_start
        || !window.contains(stack_pointer, stack_top - stack_pointer)
    {
        return Err(ElfError::SegmentAddress);
    }

    let mut slot = table_start;
    let write_word =
        |image: &mut [u8; INITIAL_STACK_IMAGE_BYTES], offset: &mut usize, value: u64| {
            image[*offset..*offset + 8].copy_from_slice(&value.to_le_bytes());
            *offset += 8;
        };
    write_word(&mut image, &mut slot, args.len() as u64);
    for pointer in arg_ptrs.iter().take(args.len()) {
        write_word(&mut image, &mut slot, *pointer);
    }
    write_word(&mut image, &mut slot, 0);
    for pointer in env_ptrs.iter().take(env.len()) {
        write_word(&mut image, &mut slot, *pointer);
    }
    write_word(&mut image, &mut slot, 0);
    write_word(&mut image, &mut slot, 0); // AT_NULL
    write_word(&mut image, &mut slot, 0);

    let mut page = stack_start;
    while page < stack_top {
        let target = sink
            .map_page(page, PF_R | PF_W)
            .ok_or(ElfError::OutOfMemory)?;
        target.fill(0);
        let page_end = page
            .checked_add(PAGE_SIZE)
            .ok_or(ElfError::AddressOverflow)?;
        let copy_start = core::cmp::max(page, stack_pointer);
        let copy_end = core::cmp::min(page_end, stack_top);
        if copy_start < copy_end {
            let source_start = (INITIAL_STACK_IMAGE_BYTES as u64)
                .checked_sub(stack_top - copy_start)
                .ok_or(ElfError::AddressOverflow)? as usize;
            let source_end = source_start + (copy_end - copy_start) as usize;
            let target_start = (copy_start - page) as usize;
            target[target_start..target_start + source_end - source_start]
                .copy_from_slice(&image[source_start..source_end]);
        }
        page = page_end;
    }
    Ok(stack_pointer)
}

/// Load one static ELF64 image with bounded argv/envp strings on its initial user stack.
/// The stack follows the x86-64 process-entry layout: argc, argv[], NULL, envp[], NULL,
/// and a terminating AT_NULL auxiliary-vector pair. The stack remains non-executable.
pub fn load_process_with_args(
    bytes: &[u8],
    window: UserWindow,
    stack_top: u64,
    stack_pages: u64,
    args: &[&[u8]],
    env: &[&[u8]],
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
        let stack_pointer = build_initial_stack(stack_top, stack_start, window, args, env, sink)?;
        Ok(ProcessImage {
            entry,
            stack_pointer,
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

/// Backward-compatible loader for fixtures that do not need arguments or environment values.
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

/// Scheduler-facing half of native process publication.
///
/// Implementations must make `spawn` atomic: on error, no runnable thread may remain
/// registered. The address space is already committed when this method is called; the
/// launcher invokes `ProcessSink::abort` if scheduler registration is refused.
pub trait ProcessScheduler {
    type Thread;
    type Error;

    fn spawn(
        &mut self,
        space: u16,
        entry: u64,
        stack_pointer: u64,
    ) -> Result<Self::Thread, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum LaunchError<E> {
    Load(ElfError),
    Schedule(E),
}

/// A process image that has both committed memory and an initial scheduler thread.
#[derive(Debug, PartialEq, Eq)]
pub struct LaunchedProcess<T> {
    pub image: ProcessImage,
    pub thread: T,
}

/// Construct an ELF process and register its first thread as one recoverable operation.
///
/// The process remains unpublished to the scheduler until the complete ELF image and stack
/// have been committed by the sink. If the scheduler rejects the initial thread, the sink
/// must reclaim the committed address space through `abort`. This function does not assign
/// PIDs or implement process-tree policy; those belong to the caller's process manager.
pub fn launch_process<S: ProcessSink, R: ProcessScheduler>(
    bytes: &[u8],
    window: UserWindow,
    stack_top: u64,
    stack_pages: u64,
    space: u16,
    sink: &mut S,
    scheduler: &mut R,
) -> Result<LaunchedProcess<R::Thread>, LaunchError<R::Error>> {
    let image =
        load_process(bytes, window, stack_top, stack_pages, sink).map_err(LaunchError::Load)?;
    match scheduler.spawn(space, image.entry, image.stack_pointer) {
        Ok(thread) => Ok(LaunchedProcess { image, thread }),
        Err(error) => {
            sink.abort();
            Err(LaunchError::Schedule(error))
        }
    }
}

/// Arguments and address-space layout for a transactional ELF launch.
pub struct ProcessLaunchOptions<'a> {
    pub window: UserWindow,
    pub stack_top: u64,
    pub stack_pages: u64,
    pub space: u16,
    pub args: &'a [&'a [u8]],
    pub env: &'a [&'a [u8]],
}

/// Argument-aware variant used by filesystem executable launch. The process image is fully
/// constructed, including argv/envp, before the scheduler can publish its first thread.
pub fn launch_process_with_args<S: ProcessSink, R: ProcessScheduler>(
    bytes: &[u8],
    options: ProcessLaunchOptions<'_>,
    sink: &mut S,
    scheduler: &mut R,
) -> Result<LaunchedProcess<R::Thread>, LaunchError<R::Error>> {
    let image = load_process_with_args(
        bytes,
        options.window,
        options.stack_top,
        options.stack_pages,
        options.args,
        options.env,
        sink,
    )
    .map_err(LaunchError::Load)?;
    match scheduler.spawn(options.space, image.entry, image.stack_pointer) {
        Ok(thread) => Ok(LaunchedProcess { image, thread }),
        Err(error) => {
            sink.abort();
            Err(LaunchError::Schedule(error))
        }
    }
}
