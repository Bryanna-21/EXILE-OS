//! Host fixtures for U2 tests: a fake physical memory arena, a scripted frame allocator, a fake
//! CR3 port and TLB, and a synthetic kernel layout.
use super::cr3::Cr3Port;
use super::layout::KERNEL_IMAGE_BASE;
use super::segments::RawSymbols;
use crate::d5_address_space::{FrameError, MemError};
use crate::e3::vm::tlb::{TlbError, TlbInvalidator};
use crate::nebula_memory_contract::{
    FrameAddr, FrameProvider, MemoryError, PhysAddr, PhysicalMemory,
};

pub const ARENA_BASE: u64 = 0x0100_0000; // 16 MiB: above the synthetic image
pub const ARENA_BYTES: usize = 8 * 1024 * 1024;

/// Fake physical memory covering `[ARENA_BASE, ARENA_BASE + ARENA_BYTES)`.
pub struct ArenaPhys {
    pub bytes: Vec<u8>,
    pub writes: usize,
    pub fail_write_after: Option<usize>,
    pub fail_write_at: Option<usize>,
}

impl ArenaPhys {
    pub fn new() -> Self {
        Self {
            bytes: vec![0; ARENA_BYTES],
            writes: 0,
            fail_write_after: None,
            fail_write_at: None,
        }
    }
    fn off(&self, pa: u64, len: u64) -> Result<usize, MemError> {
        let end = pa.checked_add(len).ok_or(MemError)?;
        if pa < ARENA_BASE || end > ARENA_BASE + ARENA_BYTES as u64 {
            return Err(MemError);
        }
        Ok((pa - ARENA_BASE) as usize)
    }
    fn tick(&mut self) -> Result<(), MemError> {
        self.writes += 1;
        if self.fail_write_at == Some(self.writes) {
            self.fail_write_at = None;
            return Err(MemError);
        }
        if self.fail_write_after.is_some_and(|n| self.writes > n) {
            return Err(MemError);
        }
        Ok(())
    }
    pub fn poke(&mut self, pa: u64, v: u64) {
        let o = self.off(pa, 8).unwrap();
        self.bytes[o..o + 8].copy_from_slice(&v.to_le_bytes());
    }
}

impl ArenaPhys {
    pub fn read_u64(&self, pa: u64) -> Result<u64, MemError> {
        if pa % 8 != 0 {
            return Err(MemError);
        }
        let o = self.off(pa, 8)?;
        Ok(u64::from_le_bytes(self.bytes[o..o + 8].try_into().unwrap()))
    }
    pub fn write_u64(&mut self, pa: u64, value: u64) -> Result<(), MemError> {
        if pa % 8 != 0 {
            return Err(MemError);
        }
        let o = self.off(pa, 8)?;
        self.tick()?;
        self.bytes[o..o + 8].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }
    pub fn read_bytes(&self, pa: u64, out: &mut [u8]) -> Result<(), MemError> {
        let o = self.off(pa, out.len() as u64)?;
        out.copy_from_slice(&self.bytes[o..o + out.len()]);
        Ok(())
    }
    pub fn write_bytes(&mut self, pa: u64, data: &[u8]) -> Result<(), MemError> {
        let o = self.off(pa, data.len() as u64)?;
        self.tick()?;
        self.bytes[o..o + data.len()].copy_from_slice(data);
        Ok(())
    }
    pub fn zero_page(&mut self, pa: u64) -> Result<(), MemError> {
        if pa % 4096 != 0 {
            return Err(MemError);
        }
        let o = self.off(pa, 4096)?;
        self.bytes[o..o + 4096].fill(0);
        Ok(())
    }
}

impl PhysicalMemory for ArenaPhys {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        ArenaPhys::read_u64(self, address.get()).map_err(|_| MemoryError::PhysicalAccessFailed)
    }
    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError> {
        ArenaPhys::write_u64(self, address.get(), value)
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }
    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError> {
        ArenaPhys::read_bytes(self, address.get(), output)
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }
    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError> {
        ArenaPhys::write_bytes(self, address.get(), input)
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }
    fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        ArenaPhys::zero_page(self, frame.get()).map_err(|_| MemoryError::PhysicalAccessFailed)
    }
}

/// Bump frame allocator over the arena's upper half with scripted failure and a free list.
pub struct FakeFrames {
    next: u64,
    end: u64,
    pub live: Vec<u64>,
    pub fail_after: Option<usize>,
    pub handed: usize,
    /// When set, the next allocation returns this (possibly bad) address once.
    pub inject: Option<u64>,
    /// Fail one free of this frame, then allow retries.
    pub fail_free_once: Option<u64>,
}

impl FakeFrames {
    pub fn new() -> Self {
        let start = ARENA_BASE + (ARENA_BYTES as u64) / 2;
        Self {
            next: start,
            end: ARENA_BASE + ARENA_BYTES as u64,
            live: Vec::new(),
            fail_after: None,
            handed: 0,
            inject: None,
            fail_free_once: None,
        }
    }
}

impl FakeFrames {
    pub fn alloc_frame(&mut self) -> Option<u64> {
        if self.fail_after.is_some_and(|n| self.handed >= n) {
            return None;
        }
        self.handed += 1;
        if let Some(pa) = self.inject.take() {
            self.live.push(pa);
            return Some(pa);
        }
        if self.next + 4096 > self.end {
            return None;
        }
        let pa = self.next;
        self.next += 4096;
        self.live.push(pa);
        Some(pa)
    }
    pub fn free_frame(&mut self, pa: u64) -> Result<(), FrameError> {
        if self.fail_free_once == Some(pa) {
            self.fail_free_once = None;
            return Err(FrameError::NotAllocated);
        }
        match self.live.iter().position(|&x| x == pa) {
            Some(i) => {
                self.live.remove(i);
                Ok(())
            }
            None => Err(FrameError::NotAllocated),
        }
    }
}

impl FrameProvider for FakeFrames {
    fn allocate_frame(&mut self) -> Result<FrameAddr, MemoryError> {
        self.alloc_frame()
            .ok_or(MemoryError::OutOfFrames)
            .and_then(FrameAddr::new)
    }
    fn release_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        self.free_frame(frame.get())
            .map_err(|_| MemoryError::NotAllocated)
    }
}

pub struct FakeCr3 {
    pub value: u64,
    pub writes: Vec<u64>,
    /// Ignore writes (simulates a CR3 that does not take the new value).
    pub stuck: bool,
}

impl FakeCr3 {
    pub fn new(v: u64) -> Self {
        Self {
            value: v,
            writes: Vec::new(),
            stuck: false,
        }
    }
}

impl Cr3Port for FakeCr3 {
    fn read(&self) -> u64 {
        self.value
    }
    unsafe fn write(&mut self, raw: u64) {
        self.writes.push(raw);
        if !self.stuck {
            self.value = raw;
        }
    }
}

pub struct FakeTlb {
    pub full: u32,
    pub fail: bool,
}

impl TlbInvalidator for FakeTlb {
    fn invalidate_page(&mut self, _v: u64) -> Result<(), TlbError> {
        Ok(())
    }
    fn invalidate_all(&mut self) -> Result<(), TlbError> {
        if self.fail {
            return Err(TlbError::HardwareFault);
        }
        self.full += 1;
        Ok(())
    }
}

/// Synthetic image: boot part at phys 1 MiB, then text/rodata/data/guard/stack.
pub fn sample_symbols() -> RawSymbols {
    let p = |phys: u64| KERNEL_IMAGE_BASE + phys;
    RawSymbols {
        text_start: p(0x11_0000),
        text_end: p(0x12_0000),
        rodata_start: p(0x12_0000),
        rodata_end: p(0x13_0000),
        data_start: p(0x13_0000),
        guard_start: p(0x14_0000),
        stack_bottom: p(0x14_1000),
        stack_top: p(0x15_1000),
        phys_start: 0x10_0000,
        phys_end: 0x15_1000,
    }
}
