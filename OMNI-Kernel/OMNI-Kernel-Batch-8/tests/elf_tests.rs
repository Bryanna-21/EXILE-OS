//! ELF64 static executable parser tests.

use omni8::elf::{self, ElfError};

const USER_START: u64 = 0x4000_0000;
const USER_END: u64 = 0x5000_0000;

#[derive(Clone, Copy)]
struct Segment {
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
}

fn put16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn executable(entry: u64, segments: &[Segment], file_len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; file_len.max(64 + 56 * segments.len())];
    bytes[0..4].copy_from_slice(b"\x7fELF");
    bytes[4] = 2;
    bytes[5] = 1;
    bytes[6] = 1;
    put16(&mut bytes, 16, 2);
    put16(&mut bytes, 18, 62);
    put32(&mut bytes, 20, 1);
    put64(&mut bytes, 24, entry);
    put64(&mut bytes, 32, 64);
    put16(&mut bytes, 52, 64);
    put16(&mut bytes, 54, 56);
    put16(&mut bytes, 56, segments.len() as u16);
    for (index, segment) in segments.iter().enumerate() {
        let offset = 64 + index * 56;
        put32(&mut bytes, offset, segment.kind);
        put32(&mut bytes, offset + 4, segment.flags);
        put64(&mut bytes, offset + 8, segment.offset);
        put64(&mut bytes, offset + 16, segment.vaddr);
        put64(&mut bytes, offset + 24, segment.vaddr);
        put64(&mut bytes, offset + 32, segment.filesz);
        put64(&mut bytes, offset + 40, segment.memsz);
        put64(&mut bytes, offset + 48, segment.align);
    }
    bytes
}

fn text_segment() -> Segment {
    Segment {
        kind: 1,
        flags: 5,
        offset: 0x200,
        vaddr: USER_START + 0x200,
        filesz: 4,
        memsz: 0x100,
        align: 0x1000,
    }
}

#[test]
fn elf_01_accepts_static_x86_64_executable() {
    let image = executable(USER_START + 0x200, &[text_segment()], 0x204);
    let parsed = elf::parse(&image, USER_START, USER_END).unwrap();
    assert_eq!(parsed.entry, USER_START + 0x200);
    assert_eq!(parsed.segment_count, 1);
    assert_eq!(parsed.image_start, USER_START);
    assert_eq!(parsed.image_end, USER_START + 0x1000);
    assert_eq!(parsed.segments[0].file_offset, 0x200);
    assert_eq!(parsed.segments[0].memory_size, 0x100);
}

#[test]
fn elf_02_accepts_separate_rx_and_rw_pages() {
    let data = Segment {
        kind: 1,
        flags: 6,
        offset: 0x1200,
        vaddr: USER_START + 0x1200,
        filesz: 8,
        memsz: 0x300,
        align: 0x1000,
    };
    let image = executable(USER_START + 0x200, &[text_segment(), data], 0x1208);
    let parsed = elf::parse(&image, USER_START, USER_END).unwrap();
    assert_eq!(parsed.segment_count, 2);
    assert_eq!(parsed.image_start, USER_START);
    assert_eq!(parsed.image_end, USER_START + 0x2000);
}

#[test]
fn elf_03_rejects_bad_identity_and_machine() {
    let good = executable(USER_START + 0x200, &[text_segment()], 0x204);
    assert_eq!(
        elf::parse(&good[..20], USER_START, USER_END),
        Err(ElfError::Truncated)
    );
    let mut bad = good.clone();
    bad[0] = 0;
    assert_eq!(elf::parse(&bad, USER_START, USER_END), Err(ElfError::Magic));
    let mut bad = good.clone();
    bad[4] = 1;
    assert_eq!(elf::parse(&bad, USER_START, USER_END), Err(ElfError::Class));
    let mut bad = good.clone();
    bad[5] = 2;
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::Endian)
    );
    let mut bad = good.clone();
    bad[6] = 0;
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::IdentVersion)
    );
    let mut bad = good.clone();
    bad[8] = 1;
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::IdentVersion)
    );
    let mut bad = good.clone();
    put32(&mut bad, 48, 1);
    assert_eq!(elf::parse(&bad, USER_START, USER_END), Err(ElfError::Flags));
    let mut bad = good.clone();
    put16(&mut bad, 16, 3);
    assert_eq!(elf::parse(&bad, USER_START, USER_END), Err(ElfError::Type));
    let mut bad = good.clone();
    put16(&mut bad, 18, 3);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::Machine)
    );
    let mut bad = good;
    put32(&mut bad, 20, 2);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::Version)
    );
}

#[test]
fn elf_04_rejects_header_and_program_table_bounds() {
    let good = executable(USER_START + 0x200, &[text_segment()], 0x204);
    let mut bad = good.clone();
    put16(&mut bad, 52, 63);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::HeaderSize)
    );
    let mut bad = good.clone();
    put16(&mut bad, 54, 32);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::ProgramHeaderSize)
    );
    let mut bad = good.clone();
    put64(&mut bad, 32, u64::MAX - 8);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::ProgramHeaderBounds)
    );
    let mut bad = good.clone();
    put16(&mut bad, 56, 33);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::TooManyHeaders)
    );
    let mut bad = good;
    put16(&mut bad, 56, 0);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::TooManyHeaders)
    );
}

#[test]
fn elf_05_rejects_segment_bounds_and_memory_errors() {
    let mut segment = text_segment();
    segment.offset = u64::MAX - 1;
    let bad = executable(USER_START + 0x200, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentFileBounds)
    );

    let mut segment = text_segment();
    segment.filesz = segment.memsz + 1;
    let bad = executable(USER_START + 0x200, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentMemorySize)
    );

    let mut segment = text_segment();
    segment.memsz = 0;
    segment.filesz = 0;
    let bad = executable(USER_START + 0x200, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentMemorySize)
    );

    let mut segment = text_segment();
    segment.filesz = 0x100;
    let bad = executable(USER_START + 0x200, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentFileBounds)
    );
}

#[test]
fn elf_06_rejects_invalid_addresses_alignment_and_wx() {
    let mut segment = text_segment();
    segment.vaddr = USER_END - 0x80;
    segment.memsz = 0x100;
    let bad = executable(segment.vaddr, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentAddress)
    );

    let mut segment = text_segment();
    segment.vaddr = USER_START + 0x200;
    segment.offset = 0x300;
    let bad = executable(segment.vaddr, &[segment], 0x304);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentAlignment)
    );

    let mut segment = text_segment();
    segment.align = 3;
    let bad = executable(segment.vaddr, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentAlignment)
    );

    let mut segment = text_segment();
    segment.flags = 7;
    let bad = executable(segment.vaddr, &[segment], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentFlags)
    );
}

#[test]
fn elf_07_rejects_overlapping_pages_unsupported_types_and_bad_entry() {
    let mut second = text_segment();
    second.offset = 0x300;
    second.vaddr = USER_START + 0x300;
    let bad = executable(USER_START + 0x200, &[text_segment(), second], 0x304);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentOverlap)
    );

    let mut unsupported = text_segment();
    unsupported.kind = 2;
    let bad = executable(USER_START + 0x200, &[unsupported], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentType)
    );

    let mut nonexec = text_segment();
    nonexec.flags = 4;
    let bad = executable(USER_START + 0x200, &[nonexec], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::EntryNotExecutable)
    );

    let mut no_load = text_segment();
    no_load.kind = 0;
    let bad = executable(USER_START + 0x200, &[no_load], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::NoLoadSegments)
    );
}

#[test]
fn elf_08_rejects_executable_stack_and_partial_page_escape() {
    let stack = Segment {
        kind: 0x6474_e551,
        flags: 7,
        offset: 0,
        vaddr: 0,
        filesz: 0,
        memsz: 0,
        align: 16,
    };
    let bad = executable(USER_START + 0x200, &[text_segment(), stack], 0x204);
    assert_eq!(
        elf::parse(&bad, USER_START, USER_END),
        Err(ElfError::SegmentFlags)
    );

    let image = executable(USER_START + 0x200, &[text_segment()], 0x204);
    assert_eq!(
        elf::parse(&image, USER_START + 1, USER_END),
        Err(ElfError::SegmentAddress)
    );
}

struct TestSink {
    pages: Vec<(u64, u32, [u8; 4096])>,
    fail_at: Option<u64>,
}

impl elf::PageSink for TestSink {
    fn map_page(&mut self, virtual_page: u64, flags: u32) -> Option<&mut [u8; 4096]> {
        if self.fail_at == Some(virtual_page) {
            return None;
        }
        self.pages.push((virtual_page, flags, [0xA5; 4096]));
        Some(&mut self.pages.last_mut()?.2)
    }
}

#[test]
fn elf_09_load_copies_file_bytes_and_zeros_bss() {
    let mut bytes = executable(USER_START + 0x200, &[text_segment()], 0x204);
    bytes[0x200..0x204].copy_from_slice(b"CODE");
    let parsed = elf::parse(&bytes, USER_START, USER_END).unwrap();
    let mut sink = TestSink {
        pages: Vec::new(),
        fail_at: None,
    };
    assert_eq!(
        elf::load(&bytes, &parsed, &mut sink),
        Ok(USER_START + 0x200)
    );
    assert_eq!(sink.pages.len(), 1);
    assert_eq!(sink.pages[0].0, USER_START);
    assert_eq!(sink.pages[0].1, 5);
    assert_eq!(&sink.pages[0].2[0x200..0x204], b"CODE");
    assert!(sink.pages[0].2[..0x200].iter().all(|byte| *byte == 0));
    assert!(sink.pages[0].2[0x204..].iter().all(|byte| *byte == 0));
}

#[test]
fn elf_10_loads_each_page_with_its_own_permissions() {
    let data = Segment {
        kind: 1,
        flags: 6,
        offset: 0x1200,
        vaddr: USER_START + 0x1200,
        filesz: 8,
        memsz: 0x300,
        align: 0x1000,
    };
    let mut bytes = executable(USER_START + 0x200, &[data, text_segment()], 0x1208);
    bytes[0x200..0x204].copy_from_slice(b"CODE");
    bytes[0x1200..0x1208].copy_from_slice(b"DATA1234");
    let parsed = elf::parse(&bytes, USER_START, USER_END).unwrap();
    let mut sink = TestSink {
        pages: Vec::new(),
        fail_at: None,
    };
    elf::load(&bytes, &parsed, &mut sink).unwrap();
    assert_eq!(sink.pages.len(), 2);
    assert_eq!(sink.pages[0].0, USER_START);
    assert_eq!(sink.pages[0].1, 5);
    assert_eq!(&sink.pages[0].2[0x200..0x204], b"CODE");
    assert_eq!(sink.pages[1].0, USER_START + 0x1000);
    assert_eq!(sink.pages[1].1, 6);
    assert_eq!(&sink.pages[1].2[0x200..0x208], b"DATA1234");
    assert!(sink.pages[1].2[0x208..].iter().all(|byte| *byte == 0));
}

#[test]
fn elf_11_loader_reports_page_allocation_failure() {
    let bytes = executable(USER_START + 0x200, &[text_segment()], 0x204);
    let parsed = elf::parse(&bytes, USER_START, USER_END).unwrap();
    let mut sink = TestSink {
        pages: Vec::new(),
        fail_at: Some(USER_START),
    };
    assert_eq!(
        elf::load(&bytes, &parsed, &mut sink),
        Err(ElfError::OutOfMemory)
    );
}
