//! Bounds-checked ELF64 executable validation for the OMNI x86-64 user loader.
//!
//! This parser deliberately accepts only static ET_EXEC images with ordinary PT_LOAD
//! segments. Dynamic linking, interpreters, TLS and writable-executable mappings are rejected.

pub const ELF_HEADER_BYTES: usize = 64;
pub const PROGRAM_HEADER_BYTES: usize = 56;
pub const MAX_PROGRAM_HEADERS: usize = 32;
pub const MAX_LOAD_SEGMENTS: usize = 16;

const ET_EXEC: u16 = 2;
const EM_X86_64: u16 = 62;
const EV_CURRENT: u32 = 1;
const PT_NULL: u32 = 0;
const PT_LOAD: u32 = 1;
const PT_NOTE: u32 = 4;
const PT_PHDR: u32 = 6;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;
pub const PAGE_SIZE: u64 = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ElfError {
    Truncated,
    Magic,
    Class,
    Endian,
    IdentVersion,
    Type,
    Machine,
    Version,
    Flags,
    HeaderSize,
    ProgramHeaderSize,
    TooManyHeaders,
    ProgramHeaderBounds,
    TooManySegments,
    SegmentType,
    SegmentFlags,
    SegmentFileBounds,
    SegmentMemorySize,
    SegmentAddress,
    SegmentAlignment,
    SegmentOverlap,
    NoLoadSegments,
    EntryNotExecutable,
    AddressOverflow,
    OutOfMemory,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LoadSegment {
    pub file_offset: u64,
    pub file_size: u64,
    pub memory_size: u64,
    pub virtual_address: u64,
    pub flags: u32,
    pub alignment: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ElfImage {
    pub entry: u64,
    pub segments: [LoadSegment; MAX_LOAD_SEGMENTS],
    pub segment_count: usize,
    pub image_start: u64,
    pub image_end: u64,
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn checked_end(start: u64, len: u64) -> Result<u64, ElfError> {
    start.checked_add(len).ok_or(ElfError::AddressOverflow)
}

fn page_floor(value: u64) -> u64 {
    value & !(PAGE_SIZE - 1)
}

fn page_ceil(value: u64) -> Result<u64, ElfError> {
    value
        .checked_add(PAGE_SIZE - 1)
        .map(|v| v & !(PAGE_SIZE - 1))
        .ok_or(ElfError::AddressOverflow)
}

/// Parse and validate a static x86-64 executable constrained to the supplied user range.
///
/// The parser rejects overlapping page mappings, not merely overlapping byte ranges, because
/// the current page-table interface assigns permissions per page.
pub fn parse(bytes: &[u8], user_start: u64, user_end: u64) -> Result<ElfImage, ElfError> {
    if bytes.len() < ELF_HEADER_BYTES {
        return Err(ElfError::Truncated);
    }
    if &bytes[0..4] != b"\x7fELF" {
        return Err(ElfError::Magic);
    }
    if bytes[4] != 2 {
        return Err(ElfError::Class);
    }
    if bytes[5] != 1 {
        return Err(ElfError::Endian);
    }
    if bytes[6] != 1 || bytes[7] != 0 || bytes[8..16].iter().any(|&b| b != 0) {
        return Err(ElfError::IdentVersion);
    }
    if u16_at(bytes, 16) != ET_EXEC {
        return Err(ElfError::Type);
    }
    if u16_at(bytes, 18) != EM_X86_64 {
        return Err(ElfError::Machine);
    }
    if u32_at(bytes, 20) != EV_CURRENT {
        return Err(ElfError::Version);
    }
    if u32_at(bytes, 48) != 0 {
        return Err(ElfError::Flags);
    }
    let entry = u64_at(bytes, 24);
    let phoff = u64_at(bytes, 32);
    if u16_at(bytes, 52) as usize != ELF_HEADER_BYTES {
        return Err(ElfError::HeaderSize);
    }
    if u16_at(bytes, 54) as usize != PROGRAM_HEADER_BYTES {
        return Err(ElfError::ProgramHeaderSize);
    }
    let phnum = u16_at(bytes, 56) as usize;
    if phnum == 0 || phnum > MAX_PROGRAM_HEADERS {
        return Err(ElfError::TooManyHeaders);
    }
    let table_bytes = (PROGRAM_HEADER_BYTES as u64)
        .checked_mul(phnum as u64)
        .ok_or(ElfError::ProgramHeaderBounds)?;
    let table_end = phoff
        .checked_add(table_bytes)
        .ok_or(ElfError::ProgramHeaderBounds)?;
    if phoff < ELF_HEADER_BYTES as u64 || phoff % 8 != 0 || table_end > bytes.len() as u64 {
        return Err(ElfError::ProgramHeaderBounds);
    }
    if user_start >= user_end {
        return Err(ElfError::SegmentAddress);
    }

    let mut image = ElfImage {
        entry,
        segments: [LoadSegment::default(); MAX_LOAD_SEGMENTS],
        segment_count: 0,
        image_start: u64::MAX,
        image_end: 0,
    };
    let mut entry_executable = false;

    for index in 0..phnum {
        let offset = phoff as usize + index * PROGRAM_HEADER_BYTES;
        let kind = u32_at(bytes, offset);
        if kind == PT_NULL || kind == PT_NOTE || kind == PT_PHDR {
            continue;
        }
        if kind == PT_GNU_STACK {
            if u32_at(bytes, offset + 4) & PF_X != 0 {
                return Err(ElfError::SegmentFlags);
            }
            continue;
        }
        if kind != PT_LOAD {
            return Err(ElfError::SegmentType);
        }
        if image.segment_count == MAX_LOAD_SEGMENTS {
            return Err(ElfError::TooManySegments);
        }
        let flags = u32_at(bytes, offset + 4);
        let file_offset = u64_at(bytes, offset + 8);
        let virtual_address = u64_at(bytes, offset + 16);
        let file_size = u64_at(bytes, offset + 32);
        let memory_size = u64_at(bytes, offset + 40);
        let alignment = u64_at(bytes, offset + 48);
        if flags & !(PF_R | PF_W | PF_X) != 0
            || flags & PF_R == 0
            || flags & (PF_W | PF_X) == (PF_W | PF_X)
        {
            return Err(ElfError::SegmentFlags);
        }
        if memory_size == 0 || file_size > memory_size {
            return Err(ElfError::SegmentMemorySize);
        }
        let file_end = file_offset
            .checked_add(file_size)
            .ok_or(ElfError::SegmentFileBounds)?;
        if file_end > bytes.len() as u64 {
            return Err(ElfError::SegmentFileBounds);
        }
        let memory_end = checked_end(virtual_address, memory_size)?;
        if virtual_address < user_start || memory_end > user_end || virtual_address >= memory_end {
            return Err(ElfError::SegmentAddress);
        }
        if alignment > 1
            && (!alignment.is_power_of_two()
                || virtual_address % alignment != file_offset % alignment)
        {
            return Err(ElfError::SegmentAlignment);
        }
        let page_start = page_floor(virtual_address);
        let page_end = page_ceil(memory_end)?;
        if page_start < user_start || page_end > user_end {
            return Err(ElfError::SegmentAddress);
        }
        for existing in &image.segments[..image.segment_count] {
            let existing_start = page_floor(existing.virtual_address);
            let existing_end =
                page_ceil(checked_end(existing.virtual_address, existing.memory_size)?)?;
            if page_start < existing_end && existing_start < page_end {
                return Err(ElfError::SegmentOverlap);
            }
        }
        if flags & PF_X != 0 && entry >= virtual_address && entry < memory_end {
            entry_executable = true;
        }
        image.image_start = image.image_start.min(page_start);
        image.image_end = image.image_end.max(page_end);
        image.segments[image.segment_count] = LoadSegment {
            file_offset,
            file_size,
            memory_size,
            virtual_address,
            flags,
            alignment,
        };
        image.segment_count += 1;
    }

    if image.segment_count == 0 {
        return Err(ElfError::NoLoadSegments);
    }
    if !entry_executable {
        return Err(ElfError::EntryNotExecutable);
    }
    // Normalize program-header order so page mappings are always requested in VA order.
    for index in 1..image.segment_count {
        let segment = image.segments[index];
        let mut cursor = index;
        while cursor > 0 && image.segments[cursor - 1].virtual_address > segment.virtual_address {
            image.segments[cursor] = image.segments[cursor - 1];
            cursor -= 1;
        }
        image.segments[cursor] = segment;
    }
    Ok(image)
}

/// A page mapper supplied by the kernel's frame allocator and address-space builder.
pub trait PageSink {
    /// Return a writable, zeroable page for this virtual page and ELF permission mask.
    fn map_page(&mut self, virtual_page: u64, flags: u32) -> Option<&mut [u8; PAGE_SIZE as usize]>;
}

/// Populate every validated PT_LOAD page, zeroing BSS and preserving segment permissions.
///
/// Page mappings are requested in ascending virtual-address order. A missing frame or mapping
/// is reported as OutOfMemory; callers must discard the partially built address space on error.
pub fn load(bytes: &[u8], image: &ElfImage, sink: &mut impl PageSink) -> Result<u64, ElfError> {
    for segment in &image.segments[..image.segment_count] {
        let memory_end = checked_end(segment.virtual_address, segment.memory_size)?;
        let file_end = checked_end(segment.virtual_address, segment.file_size)?;
        let mut page = page_floor(segment.virtual_address);
        let page_end = page_ceil(memory_end)?;
        while page < page_end {
            let target = sink
                .map_page(page, segment.flags)
                .ok_or(ElfError::OutOfMemory)?;
            target.fill(0);
            let copy_start = page.max(segment.virtual_address);
            let copy_end = (page + PAGE_SIZE).min(file_end);
            if copy_start < copy_end {
                let source_start = segment
                    .file_offset
                    .checked_add(copy_start - segment.virtual_address)
                    .ok_or(ElfError::SegmentFileBounds)?
                    as usize;
                let source_end = source_start
                    .checked_add((copy_end - copy_start) as usize)
                    .ok_or(ElfError::SegmentFileBounds)?;
                let destination_start = (copy_start - page) as usize;
                let destination_end = destination_start + (copy_end - copy_start) as usize;
                let source = bytes
                    .get(source_start..source_end)
                    .ok_or(ElfError::SegmentFileBounds)?;
                target[destination_start..destination_end].copy_from_slice(source);
            }
            page = page
                .checked_add(PAGE_SIZE)
                .ok_or(ElfError::AddressOverflow)?;
        }
    }
    Ok(image.entry)
}
