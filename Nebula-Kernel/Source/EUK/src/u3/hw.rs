//! Hardware access for U3 on the running kernel (compiled only into freestanding builds).
//! `DirectPhys` reads and writes page-table memory through the U2 direct map, so U3 no longer
//! depends on the transitional identity window. `run_on_stack` executes a function on a mapped
//! U3 stack.
use crate::nebula_memory_contract::{FrameAddr, MemoryError, PhysAddr, PhysicalMemory};
use crate::u2::layout::{DIRECT_MAP_BASE, DIRECT_MAP_LIMIT};

pub struct DirectPhys;

impl DirectPhys {
    fn ptr(pa: u64, len: u64) -> Result<*mut u8, MemError> {
        let end = pa.checked_add(len).ok_or(MemError)?;
        if pa == 0 || end > DIRECT_MAP_LIMIT {
            return Err(MemError);
        }
        Ok((DIRECT_MAP_BASE + pa) as *mut u8)
    }

    fn read_word(&self, pa: u64) -> Result<u64, MemError> {
        if pa % 8 != 0 {
            return Err(MemError);
        }
        // SAFETY: bounds-checked against the direct map, which is mapped RW for usable RAM.
        Ok(unsafe { (Self::ptr(pa, 8)? as *const u64).read_volatile() })
    }

    fn write_word(&mut self, pa: u64, value: u64) -> Result<(), MemError> {
        if pa % 8 != 0 {
            return Err(MemError);
        }
        // SAFETY: as above; the caller (a U3 transaction) owns this table frame.
        unsafe { (Self::ptr(pa, 8)? as *mut u64).write_volatile(value) };
        Ok(())
    }

    fn read_range(&self, pa: u64, out: &mut [u8]) -> Result<(), MemError> {
        let p = Self::ptr(pa, out.len() as u64)?;
        for (i, b) in out.iter_mut().enumerate() {
            // SAFETY: range checked above.
            *b = unsafe { p.add(i).read_volatile() };
        }
        Ok(())
    }

    fn write_range(&mut self, pa: u64, data: &[u8]) -> Result<(), MemError> {
        let p = Self::ptr(pa, data.len() as u64)?;
        for (i, b) in data.iter().enumerate() {
            // SAFETY: range checked above.
            unsafe { p.add(i).write_volatile(*b) };
        }
        Ok(())
    }

    fn zero_page(&mut self, pa: u64) -> Result<(), MemError> {
        if pa % 4096 != 0 {
            return Err(MemError);
        }
        let p = Self::ptr(pa, 4096)?;
        for i in 0..4096 {
            // SAFETY: range checked above.
            unsafe { p.add(i).write_volatile(0) };
        }
        Ok(())
    }
}

impl PhysicalMemory for DirectPhys {
    fn read_u64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        self.read_word(address.get())
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }

    fn write_u64(&mut self, address: PhysAddr, value: u64) -> Result<(), MemoryError> {
        self.write_word(address.get(), value)
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }

    fn read_bytes(&self, address: PhysAddr, output: &mut [u8]) -> Result<(), MemoryError> {
        self.read_range(address.get(), output)
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }

    fn write_bytes(&mut self, address: PhysAddr, input: &[u8]) -> Result<(), MemoryError> {
        self.write_range(address.get(), input)
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }

    fn zero_frame(&mut self, frame: FrameAddr) -> Result<(), MemoryError> {
        self.zero_page(frame.get())
            .map_err(|_| MemoryError::PhysicalAccessFailed)
    }
}

/// Calls `f` with RSP set to `top`, then restores the original RSP.
///
/// # Safety
/// `top` must be the 16-byte-aligned top of a mapped, writable stack that nothing else uses,
/// and `f` must not unwind.
pub unsafe fn run_on_stack(top: u64, f: extern "C" fn()) {
    // SAFETY: r12 is callee-saved, so it still holds the old RSP when `f` returns.
    unsafe {
        core::arch::asm!(
            "mov r12, rsp",
            "mov rsp, {top}",
            "call {f}",
            "mov rsp, r12",
            top = in(reg) top,
            f = in(reg) f,
            out("r12") _,
            clobber_abi("C"),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MemError;
