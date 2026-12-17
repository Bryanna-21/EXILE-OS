//! Transactional ELF process-image construction tests.

use std::collections::BTreeMap;

use omni8::elf::{self, ElfError, PageSink, PAGE_SIZE};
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

fn put16(b: &mut [u8], o: usize, v: u16) { b[o..o+2].copy_from_slice(&v.to_le_bytes()); }
fn put32(b: &mut [u8], o: usize, v: u32) { b[o..o+4].copy_from_slice(&v.to_le_bytes()); }
fn put64(b: &mut [u8], o: usize, v: u64) { b[o..o+8].copy_from_slice(&v.to_le_bytes()); }

fn executable(segments: &[Segment]) -> Vec<u8> {
    let len = segments.iter().map(|s| (s.offset + s.filesz) as usize).max().unwrap_or(120);
    let mut b = vec![0u8; len.max(64 + 56 * segments.len())];
    b[0..4].copy_from_slice(b"\x7fELF");
    b[4..7].copy_from_slice(&[2, 1, 1]);
    put16(&mut b, 16, 2); put16(&mut b, 18, 62); put32(&mut b, 20, 1);
    put64(&mut b, 24, USER_START + 0x200); put64(&mut b, 32, 64);
    put16(&mut b, 52, 64); put16(&mut b, 54, 56); put16(&mut b, 56, segments.len() as u16);
    for (i,s) in segments.iter().enumerate() {
        let o=64+i*56;
        put32(&mut b,o,1); put32(&mut b,o+4,s.flags);
        put64(&mut b,o+8,s.offset); put64(&mut b,o+16,s.vaddr);
        put64(&mut b,o+24,s.vaddr); put64(&mut b,o+32,s.filesz);
        put64(&mut b,o+40,s.memsz); put64(&mut b,o+48,0x1000);
        for n in 0..s.filesz as usize { b[s.offset as usize+n]=(n as u8).wrapping_add(0x40); }
    }
    b
}

struct Sink {
    pages: BTreeMap<u64, Box<[u8; PAGE_SIZE as usize]>>,
    flags: BTreeMap<u64,u32>,
    begun: bool,
    committed: bool,
    aborted: bool,
    fail_at: Option<u64>,
}
impl Sink { fn new() -> Self { Self { pages:BTreeMap::new(), flags:BTreeMap::new(), begun:false, committed:false, aborted:false, fail_at:None } } }
impl PageSink for Sink {
    fn map_page(&mut self, va:u64, flags:u32)->Option<&mut [u8;PAGE_SIZE as usize]> {
        if self.fail_at == Some(va) { return None; }
        self.flags.insert(va,flags);
        Some(self.pages.entry(va).or_insert_with(|| Box::new([0;PAGE_SIZE as usize])))
    }
}
impl ProcessSink for Sink {
    fn begin(&mut self)->bool { self.begun=true; true }
    fn commit(&mut self,_:u64,_:u64)->bool { self.committed=true; true }
    fn abort(&mut self) { self.aborted=true; self.pages.clear(); self.flags.clear(); }
}

fn text() -> Segment { Segment { flags:5, offset:0x200, vaddr:USER_START+0x200, filesz:4, memsz:0x180 } }

#[test]
fn process_01_loads_elf_bss_and_non_executable_stack_transactionally() {
    let mut data=Segment { flags:6, offset:0x1200, vaddr:USER_START+0x1200, filesz:4, memsz:0x180 };
    let bytes=executable(&[text(),data]);
    let mut sink=Sink::new();
    let loaded=process::load_process(&bytes,UserWindow{start:USER_START,end:USER_END},STACK_TOP,2,&mut sink).unwrap();
    assert_eq!(loaded.entry,USER_START+0x200);
    assert_eq!(loaded.stack_start,STACK_TOP-2*PAGE_SIZE);
    assert_eq!(loaded.stack_pointer,STACK_TOP);
    assert!(sink.committed && !sink.aborted);
    assert_eq!(sink.pages[&USER_START][0x200],0x40);
    assert_eq!(sink.pages[&USER_START][0x204],0);
    assert_eq!(sink.pages[&(USER_START+0x1000)][0x200],0x40);
    assert_eq!(sink.pages[&loaded.stack_start][0],0);
    assert_eq!(sink.flags[&loaded.stack_start],6);
    assert_eq!(sink.flags[&USER_START],5);
}

#[test]
fn process_02_rejects_bad_stack_and_aborts_without_publication() {
    let bytes=executable(&[text()]);
    for (top,pages) in [(STACK_TOP,0),(STACK_TOP,process::MAX_STACK_PAGES+1),(USER_START+PAGE_SIZE,1)] {
        let mut sink=Sink::new();
        assert!(process::load_process(&bytes,UserWindow{start:USER_START,end:USER_END},top,pages,&mut sink).is_err());
        assert!(sink.aborted && !sink.committed);
        assert!(sink.pages.is_empty());
    }
}

#[test]
fn process_03_rejects_stack_image_overlap() {
    let bytes=executable(&[text()]);
    let mut sink=Sink::new();
    let top=USER_START+2*PAGE_SIZE;
    assert_eq!(process::load_process(&bytes,UserWindow{start:USER_START,end:USER_END},top,1,&mut sink),Err(ElfError::SegmentOverlap));
    assert!(sink.aborted && !sink.committed);
}

#[test]
fn process_04_aborts_partial_load_when_page_allocation_fails() {
    let bytes=executable(&[text()]);
    let mut sink=Sink::new();
    sink.fail_at=Some(STACK_TOP-PAGE_SIZE);
    assert_eq!(process::load_process(&bytes,UserWindow{start:USER_START,end:USER_END},STACK_TOP,2,&mut sink),Err(ElfError::OutOfMemory));
    assert!(sink.aborted && !sink.committed);
    assert!(sink.pages.is_empty());
}

#[test]
fn process_05_aborts_when_sink_refuses_commit() {
    struct RejectCommit(Sink);
    impl PageSink for RejectCommit {
        fn map_page(&mut self,va:u64,flags:u32)->Option<&mut [u8;PAGE_SIZE as usize]> { self.0.map_page(va,flags) }
    }
    impl ProcessSink for RejectCommit {
        fn begin(&mut self)->bool { self.0.begin() }
        fn commit(&mut self,_:u64,_:u64)->bool { false }
        fn abort(&mut self) { self.0.abort(); }
    }
    let bytes=executable(&[text()]);
    let mut sink=RejectCommit(Sink::new());
    assert_eq!(process::load_process(&bytes,UserWindow{start:USER_START,end:USER_END},STACK_TOP,1,&mut sink),Err(ElfError::OutOfMemory));
    assert!(sink.0.aborted && !sink.0.committed);
    assert!(sink.0.pages.is_empty());
}
