//! Production `PageTableMemory` over an explicit, validated physical window.
//!
//! A `DirectMapBackend` owns no memory. It is built from one contiguous window of
//! physical frames that the kernel has mapped writable at a known virtual base (the
//! direct map). Every access is translated `physical -> offset -> pointer` only after
//! the physical address is proven page-aligned, inside the window, and registered as a
//! live table by `zero_table`. No physical address is ever cast to a pointer outside
//! the window, and unregistered frames cannot be read or written.
use super::backend::{BackendError, PageTableMemory};
use super::geometry::PAGE_SIZE;
const ENTRIES: usize = 512;
const TABLE_BYTES: u64 = PAGE_SIZE;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowError {
    Null,
    Unaligned,
    Empty,
    Overflow,
}
pub struct DirectMapBackend<const N: usize> {
    virt_base: *mut u8,
    phys_base: u64,
    bytes: u64,
    live: [Option<u64>; N],
}
impl<const N: usize> DirectMapBackend<N> {
    /// # Safety
    /// `virt_base` must point to `pages` * 4096 bytes that are valid for reads and
    /// writes for the lifetime of the backend, are 4096-aligned, are exclusively used
    /// as page-table storage through this backend, and correspond to physical memory
    /// starting at `phys_base`.
    pub unsafe fn new(virt_base: *mut u8, phys_base: u64, pages: u64) -> Result<Self, WindowError> {
        if virt_base.is_null() {
            return Err(WindowError::Null);
        }
        if (virt_base as usize) & 0xfff != 0 || phys_base & 0xfff != 0 {
            return Err(WindowError::Unaligned);
        }
        if pages == 0 {
            return Err(WindowError::Empty);
        }
        let bytes = pages.checked_mul(PAGE_SIZE).ok_or(WindowError::Overflow)?;
        phys_base.checked_add(bytes).ok_or(WindowError::Overflow)?;
        usize::try_from(bytes).map_err(|_| WindowError::Overflow)?;
        Ok(Self {
            virt_base,
            phys_base,
            bytes,
            live: [None; N],
        })
    }
    fn offset(&self, physical: u64) -> Result<usize, BackendError> {
        if physical & 0xfff != 0 {
            return Err(BackendError::UnknownTable);
        }
        let off = physical
            .checked_sub(self.phys_base)
            .ok_or(BackendError::UnknownTable)?;
        if off.checked_add(TABLE_BYTES).is_none_or(|e| e > self.bytes) {
            return Err(BackendError::UnknownTable);
        }
        Ok(off as usize)
    }
    fn live_offset(&self, physical: u64) -> Result<usize, BackendError> {
        let off = self.offset(physical)?;
        if !self.live.contains(&Some(physical)) {
            return Err(BackendError::UnknownTable);
        }
        Ok(off)
    }
    pub fn table_count(&self) -> usize {
        self.live.iter().flatten().count()
    }
    fn slot(&self, off: usize, index: usize) -> *mut u64 {
        // SAFETY: `off` was validated to leave a full 4096-byte table inside the window
        // and `index < 512`, so the entry lies inside it; the window is 4096-aligned.
        unsafe { self.virt_base.add(off).cast::<u64>().add(index) }
    }
}
impl<const N: usize> PageTableMemory for DirectMapBackend<N> {
    fn zero_table(&mut self, physical: u64) -> Result<(), BackendError> {
        let off = self.offset(physical)?;
        if self.live.contains(&Some(physical)) {
            return Err(BackendError::UnknownTable);
        }
        let free = self
            .live
            .iter()
            .position(Option::is_none)
            .ok_or(BackendError::Capacity)?;
        for i in 0..ENTRIES {
            // SAFETY: see `slot`; volatile because hardware walks this memory.
            unsafe { self.slot(off, i).write_volatile(0) };
        }
        self.live[free] = Some(physical);
        Ok(())
    }
    fn zero_table_owned(
        &mut self,
        physical: u64,
        lease: super::frame_source::FrameLease,
    ) -> Result<(), BackendError> {
        if physical != lease.physical() {
            return Err(BackendError::PhysicalMismatch);
        }
        // The caller validates the lease with its FrameSource immediately before
        // this call. Keep physical-window validation and registration centralized
        // in zero_table so owned frames cannot bypass direct-map bounds.
        self.zero_table(physical)
    }
    fn read_entry(&self, table: u64, index: usize) -> Result<u64, BackendError> {
        if index >= ENTRIES {
            return Err(BackendError::Index);
        }
        let off = self.live_offset(table)?;
        // SAFETY: see `slot`.
        Ok(unsafe { self.slot(off, index).read_volatile() })
    }
    fn write_entry(&mut self, table: u64, index: usize, value: u64) -> Result<(), BackendError> {
        if index >= ENTRIES {
            return Err(BackendError::Index);
        }
        let off = self.live_offset(table)?;
        // SAFETY: see `slot`.
        unsafe { self.slot(off, index).write_volatile(value) };
        Ok(())
    }
    fn release_table(&mut self, physical: u64) {
        if let Some(s) = self.live.iter_mut().find(|s| **s == Some(physical)) {
            *s = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    fn window(n: usize) -> std::boxed::Box<[Page]> {
        (0..n).map(|_| Page([0xAA; 4096])).collect()
    }
    #[test]
    fn rejects_bad_windows() {
        let mut w = window(2);
        let p = w.as_mut_ptr().cast::<u8>();
        // SAFETY: each call is expected to be rejected by validation before any access;
        // `p` points into `w`, a live, 4096-aligned buffer that outlives the calls.
        unsafe {
            assert_eq!(
                DirectMapBackend::<2>::new(core::ptr::null_mut(), 0x1000, 1).err(),
                Some(WindowError::Null)
            );
            assert_eq!(
                DirectMapBackend::<2>::new(p, 0x1001, 1).err(),
                Some(WindowError::Unaligned)
            );
            assert_eq!(
                DirectMapBackend::<2>::new(p.add(1), 0x1000, 1).err(),
                Some(WindowError::Unaligned)
            );
            assert_eq!(
                DirectMapBackend::<2>::new(p, 0x1000, 0).err(),
                Some(WindowError::Empty)
            );
            assert_eq!(
                DirectMapBackend::<2>::new(p, 0x1000, u64::MAX).err(),
                Some(WindowError::Overflow)
            );
            assert_eq!(
                DirectMapBackend::<2>::new(p, u64::MAX & !0xfff, 1).err(),
                Some(WindowError::Overflow)
            );
        }
    }
    #[test]
    fn zeroes_validates_and_isolates() {
        let mut w = window(2);
        // SAFETY: `w` is a live, 4096-aligned, writable 2-page buffer used only through `b`.
        let mut b =
            unsafe { DirectMapBackend::<2>::new(w.as_mut_ptr().cast(), 0x10_0000, 2).unwrap() };
        assert_eq!(b.read_entry(0x10_0000, 0), Err(BackendError::UnknownTable)); // unregistered
        b.zero_table(0x10_0000).unwrap();
        assert_eq!(b.zero_table(0x10_0000), Err(BackendError::UnknownTable)); // double
        for i in [0, 255, 511] {
            assert_eq!(b.read_entry(0x10_0000, i), Ok(0)); // 0xAA fill was cleared
        }
        b.write_entry(0x10_0000, 7, 0xdead_b000 | 1).unwrap();
        assert_eq!(b.read_entry(0x10_0000, 7), Ok(0xdead_b000 | 1));
        assert_eq!(b.read_entry(0x10_0000, 512), Err(BackendError::Index));
        assert_eq!(b.write_entry(0x10_0000, 512, 0), Err(BackendError::Index));
        // Out-of-window, below-window, unaligned, and last-frame-straddling addresses.
        for bad in [0x20_0000u64, 0xf_f000, 0x10_0800, u64::MAX, 0x10_2000] {
            assert_eq!(
                b.zero_table(bad),
                Err(BackendError::UnknownTable),
                "{bad:#x}"
            );
            assert_eq!(b.read_entry(bad, 0), Err(BackendError::UnknownTable));
        }
        // Neighbouring frame untouched by writes to the first.
        assert_eq!(w[1].0[0], 0xAA);
    }
    #[test]
    fn owned_zeroing_requires_the_lease_to_match_the_physical_frame() {
        let mut w = window(2);
        // SAFETY: w is a live, 4096-aligned, writable 2-page buffer used only through b.
        let mut b =
            unsafe { DirectMapBackend::<2>::new(w.as_mut_ptr().cast(), 0x20_0000, 2).unwrap() };
        let lease = super::super::frame_source::FrameLease::new(0, 1, 0x20_0000);
        assert_eq!(
            b.zero_table_owned(0x20_1000, lease),
            Err(BackendError::PhysicalMismatch)
        );
        assert_eq!(b.table_count(), 0);
        b.zero_table_owned(0x20_0000, lease).unwrap();
        assert_eq!(b.table_count(), 1);
        assert_eq!(b.read_entry(0x20_0000, 0), Ok(0));
    }
    #[test]
    fn capacity_and_release() {
        let mut w = window(3);
        // SAFETY: `w` is a live, 4096-aligned, writable 3-page buffer used only through `b`.
        let mut b =
            unsafe { DirectMapBackend::<2>::new(w.as_mut_ptr().cast(), 0x1000, 3).unwrap() };
        b.zero_table(0x1000).unwrap();
        b.zero_table(0x2000).unwrap();
        assert_eq!(b.zero_table(0x3000), Err(BackendError::Capacity));
        b.release_table(0x1000);
        assert_eq!(b.read_entry(0x1000, 0), Err(BackendError::UnknownTable));
        b.zero_table(0x3000).unwrap();
        assert_eq!(b.table_count(), 2);
    }
}
