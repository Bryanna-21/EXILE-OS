//! Transactional ELF process-image construction tests.

use std::collections::BTreeMap;

use omni8::elf::{ElfError, PAGE_SIZE, PageSink};
use omni8::paging::UserWindow;
use omni8::process::{self, ProcessSink};

const USER_START: u64 = 0x4000_0000;
const USER_END: u64 = 0x5000_0000;
const STACK_TOP: u64 = USER_END - PAGE_SIZE;

struct Segment {
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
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

fn executable(segments: &[Segment]) -> Vec<u8> {
    let len = segments
        .iter()
        .map(|segment| (segment.offset + segment.filesz) as usize)
        .max()
        .unwrap_or(120);
    let mut bytes = vec![0u8; len.max(64 + 56 * segments.len())];
    bytes[0..4].copy_from_slice(b"\x7fELF");
    bytes[4..7].copy_from_slice(&[2, 1, 1]);
    put16(&mut bytes, 16, 2);
    put16(&mut bytes, 18, 62);
    put32(&mut bytes, 20, 1);
    put64(&mut bytes, 24, USER_START + 0x200);
    put64(&mut bytes, 32, 64);
    put16(&mut bytes, 52, 64);
    put16(&mut bytes, 54, 56);
    put16(&mut bytes, 56, segments.len() as u16);

    for (index, segment) in segments.iter().enumerate() {
        let offset = 64 + index * 56;
        put32(&mut bytes, offset, 1);
        put32(&mut bytes, offset + 4, segment.flags);
        put64(&mut bytes, offset + 8, segment.offset);
        put64(&mut bytes, offset + 16, segment.vaddr);
        put64(&mut bytes, offset + 24, segment.vaddr);
        put64(&mut bytes, offset + 32, segment.filesz);
        put64(&mut bytes, offset + 40, segment.memsz);
        put64(&mut bytes, offset + 48, 0x1000);
        for index in 0..segment.filesz as usize {
            bytes[segment.offset as usize + index] = (index as u8).wrapping_add(0x40);
        }
    }
    bytes
}

struct Sink {
    pages: BTreeMap<u64, Box<[u8; PAGE_SIZE as usize]>>,
    flags: BTreeMap<u64, u32>,
    begun: bool,
    committed: bool,
    aborted: bool,
    fail_at: Option<u64>,
}

impl Sink {
    fn new() -> Self {
        Self {
            pages: BTreeMap::new(),
            flags: BTreeMap::new(),
            begun: false,
            committed: false,
            aborted: false,
            fail_at: None,
        }
    }
}

impl PageSink for Sink {
    fn map_page(&mut self, virtual_page: u64, flags: u32) -> Option<&mut [u8; PAGE_SIZE as usize]> {
        if self.fail_at == Some(virtual_page) {
            return None;
        }
        self.flags.insert(virtual_page, flags);
        Some(
            self.pages
                .entry(virtual_page)
                .or_insert_with(|| Box::new([0; PAGE_SIZE as usize])),
        )
    }
}

impl ProcessSink for Sink {
    fn begin(&mut self) -> bool {
        self.begun = true;
        true
    }

    fn commit(&mut self, _: u64, _: u64) -> bool {
        self.committed = true;
        true
    }

    fn abort(&mut self) {
        self.aborted = true;
        self.pages.clear();
        self.flags.clear();
    }
}

fn text() -> Segment {
    Segment {
        flags: 5,
        offset: 0x200,
        vaddr: USER_START + 0x200,
        filesz: 4,
        memsz: 0x180,
    }
}

fn window() -> UserWindow {
    UserWindow {
        start: USER_START,
        end: USER_END,
    }
}

#[test]
fn process_01_loads_elf_bss_and_non_executable_stack_transactionally() {
    let data = Segment {
        flags: 6,
        offset: 0x1200,
        vaddr: USER_START + 0x1200,
        filesz: 4,
        memsz: 0x180,
    };
    let bytes = executable(&[text(), data]);
    let mut sink = Sink::new();
    let loaded = process::load_process(&bytes, window(), STACK_TOP, 2, &mut sink).unwrap();

    assert_eq!(loaded.entry, USER_START + 0x200);
    assert_eq!(loaded.stack_start, STACK_TOP - 2 * PAGE_SIZE);
    assert_eq!(loaded.stack_pointer, STACK_TOP);
    assert!(sink.committed && !sink.aborted);
    assert_eq!(sink.pages[&USER_START][0x200], 0x40);
    assert_eq!(sink.pages[&USER_START][0x204], 0);
    assert_eq!(sink.pages[&(USER_START + 0x1000)][0x200], 0x40);
    assert_eq!(sink.pages[&loaded.stack_start][0], 0);
    assert_eq!(sink.flags[&loaded.stack_start], 6);
    assert_eq!(sink.flags[&USER_START], 5);
}

fn read_stack_u64(sink: &Sink, address: u64) -> u64 {
    let page = address & !(PAGE_SIZE - 1);
    let offset = (address - page) as usize;
    u64::from_le_bytes(
        sink.pages[&page][offset..offset + 8]
            .try_into()
            .expect("stack word"),
    )
}

fn read_stack_string(sink: &Sink, address: u64, expected: &[u8]) {
    for (index, byte) in expected.iter().enumerate() {
        let current = address + index as u64;
        let page = current & !(PAGE_SIZE - 1);
        let offset = (current - page) as usize;
        assert_eq!(sink.pages[&page][offset], *byte);
    }
    let end = address + expected.len() as u64;
    let page = end & !(PAGE_SIZE - 1);
    let offset = (end - page) as usize;
    assert_eq!(sink.pages[&page][offset], 0);
}

#[test]
fn process_10_builds_argc_argv_envp_and_auxv_on_user_stack() {
    let bytes = executable(&[text()]);
    let args: [&[u8]; 2] = [b"/bin/DEMO.ELF", b"hello"];
    let env: [&[u8]; 2] = [b"MODE=test", b"NEBULA=1"];
    let mut sink = Sink::new();
    let loaded =
        process::load_process_with_args(&bytes, window(), STACK_TOP, 2, &args, &env, &mut sink)
            .unwrap();

    let rsp = loaded.stack_pointer;
    assert_eq!(rsp % 16, 0);
    assert_eq!(read_stack_u64(&sink, rsp), 2);
    let argv0 = read_stack_u64(&sink, rsp + 8);
    let argv1 = read_stack_u64(&sink, rsp + 16);
    assert_eq!(read_stack_u64(&sink, rsp + 24), 0);
    let env0 = read_stack_u64(&sink, rsp + 32);
    let env1 = read_stack_u64(&sink, rsp + 40);
    assert_eq!(read_stack_u64(&sink, rsp + 48), 0);
    assert_eq!(read_stack_u64(&sink, rsp + 56), 0);
    assert_eq!(read_stack_u64(&sink, rsp + 64), 0);
    read_stack_string(&sink, argv0, b"/bin/DEMO.ELF");
    read_stack_string(&sink, argv1, b"hello");
    read_stack_string(&sink, env0, b"MODE=test");
    read_stack_string(&sink, env1, b"NEBULA=1");
    assert!(sink.committed && !sink.aborted);
}

#[test]
fn process_11_rejects_unbounded_arguments_and_environment_transactionally() {
    let bytes = executable(&[text()]);
    let too_many = [b"x".as_slice(); process::MAX_PROCESS_ARGUMENTS + 1];
    let mut sink = Sink::new();
    assert!(
        process::load_process_with_args(&bytes, window(), STACK_TOP, 2, &too_many, &[], &mut sink,)
            .is_err()
    );
    assert!(sink.aborted && !sink.committed && sink.pages.is_empty());

    let bad_env: [&[u8]; 1] = [&[b'a'; process::MAX_PROCESS_STRING + 1]];
    let mut sink = Sink::new();
    assert!(
        process::load_process_with_args(&bytes, window(), STACK_TOP, 2, &[], &bad_env, &mut sink,)
            .is_err()
    );
    assert!(sink.aborted && !sink.committed && sink.pages.is_empty());
}

#[test]
fn process_02_rejects_bad_stack_and_aborts_without_publication() {
    let bytes = executable(&[text()]);
    for (top, pages) in [
        (STACK_TOP, 0),
        (STACK_TOP, process::MAX_STACK_PAGES + 1),
        (USER_START + PAGE_SIZE, 1),
    ] {
        let mut sink = Sink::new();
        assert!(process::load_process(&bytes, window(), top, pages, &mut sink).is_err());
        assert!(sink.aborted && !sink.committed);
        assert!(sink.pages.is_empty());
    }
}

#[test]
fn process_03_rejects_stack_image_overlap() {
    let bytes = executable(&[text()]);
    let mut sink = Sink::new();
    let top = USER_START + PAGE_SIZE;
    assert_eq!(
        process::load_process(&bytes, window(), top, 1, &mut sink),
        Err(ElfError::SegmentOverlap)
    );
    assert!(sink.aborted && !sink.committed);
}

#[test]
fn process_04_aborts_partial_load_when_page_allocation_fails() {
    let bytes = executable(&[text()]);
    let mut sink = Sink::new();
    sink.fail_at = Some(STACK_TOP - PAGE_SIZE);
    assert_eq!(
        process::load_process(&bytes, window(), STACK_TOP, 2, &mut sink),
        Err(ElfError::OutOfMemory)
    );
    assert!(sink.aborted && !sink.committed);
    assert!(sink.pages.is_empty());
}

#[test]
fn process_05_aborts_when_sink_refuses_commit() {
    struct RejectCommit(Sink);

    impl PageSink for RejectCommit {
        fn map_page(
            &mut self,
            virtual_page: u64,
            flags: u32,
        ) -> Option<&mut [u8; PAGE_SIZE as usize]> {
            self.0.map_page(virtual_page, flags)
        }
    }

    impl ProcessSink for RejectCommit {
        fn begin(&mut self) -> bool {
            self.0.begin()
        }

        fn commit(&mut self, _: u64, _: u64) -> bool {
            false
        }

        fn abort(&mut self) {
            self.0.abort();
        }
    }

    let bytes = executable(&[text()]);
    let mut sink = RejectCommit(Sink::new());
    assert_eq!(
        process::load_process(&bytes, window(), STACK_TOP, 1, &mut sink),
        Err(ElfError::OutOfMemory)
    );
    assert!(sink.0.aborted && !sink.0.committed);
    assert!(sink.0.pages.is_empty());
}

struct TestScheduler {
    reject: bool,
    calls: usize,
}

impl process::ProcessScheduler for TestScheduler {
    type Thread = u32;
    type Error = &'static str;

    fn spawn(
        &mut self,
        space: u16,
        entry: u64,
        stack_pointer: u64,
    ) -> Result<Self::Thread, Self::Error> {
        self.calls += 1;
        assert_ne!(space, 0);
        assert_eq!(entry, USER_START + 0x200);
        assert_eq!(stack_pointer, STACK_TOP);
        if self.reject {
            Err("scheduler full")
        } else {
            Ok(77)
        }
    }
}

#[test]
fn process_06_launch_commits_image_before_scheduler_registration() {
    let bytes = executable(&[text()]);
    let mut sink = Sink::new();
    let mut scheduler = TestScheduler {
        reject: false,
        calls: 0,
    };
    let launched =
        process::launch_process(&bytes, window(), STACK_TOP, 2, 9, &mut sink, &mut scheduler)
            .unwrap();

    assert_eq!(launched.thread, 77);
    assert_eq!(launched.image.entry, USER_START + 0x200);
    assert!(sink.begun && sink.committed && !sink.aborted);
    assert_eq!(scheduler.calls, 1);
}

#[test]
fn process_07_scheduler_refusal_rolls_back_committed_address_space() {
    let bytes = executable(&[text()]);
    let mut sink = Sink::new();
    let mut scheduler = TestScheduler {
        reject: true,
        calls: 0,
    };
    assert_eq!(
        process::launch_process(
            &bytes,
            window(),
            STACK_TOP,
            2,
            10,
            &mut sink,
            &mut scheduler,
        ),
        Err(process::LaunchError::Schedule("scheduler full")),
    );
    assert!(sink.begun && sink.committed && sink.aborted);
    assert!(sink.pages.is_empty() && sink.flags.is_empty());
    assert_eq!(scheduler.calls, 1);
}

#[test]
fn process_08_invalid_image_never_reaches_scheduler() {
    let mut sink = Sink::new();
    let mut scheduler = TestScheduler {
        reject: false,
        calls: 0,
    };
    assert!(matches!(
        process::launch_process(
            b"not an ELF",
            window(),
            STACK_TOP,
            2,
            11,
            &mut sink,
            &mut scheduler,
        ),
        Err(process::LaunchError::Load(_)),
    ));
    assert!(sink.aborted && !sink.committed);
    assert_eq!(scheduler.calls, 0);
}

#[test]
fn process_09_module_identifiers_are_bounded_and_not_paths() {
    assert!(process::valid_module_name(b"omni-child"));
    assert!(process::valid_module_name(b"service_2.elf"));
    assert!(!process::valid_module_name(b""));
    assert!(!process::valid_module_name(
        &[b'a'; process::MAX_MODULE_NAME + 1]
    ));
    assert!(!process::valid_module_name(b"../omni-child"));
    assert!(!process::valid_module_name(b"/boot/omni-child"));
    assert!(!process::valid_module_name(b"omni child"));
    assert!(!process::valid_module_name(b"omni-child\\0"));
}
