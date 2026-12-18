//! Checked physical-to-virtual translation inside a pre-mapped physical window.
use core::ptr::NonNull;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowError {
    Empty,
    UnalignedBase,
    Overflow,
    OutsideWindow,
    NullBase,
    UnalignedPhysical,
    UnalignedVirtual,
}

pub struct MappedPhysicalWindow {
    physical_start: u64,
    length: u64,
    virtual_start: NonNull<u8>,
}

impl MappedPhysicalWindow {
    /// # Safety
    /// `virtual_start..virtual_start+length` must be a valid, writable, permanently
    /// mapped direct-map window corresponding exactly to `physical_start..+length`.
    /// The mapping must remain valid for the lifetime of this object.
    pub unsafe fn new(
        physical_start: u64,
        length: u64,
        virtual_start: *mut u8,
    ) -> Result<Self, WindowError> {
        if length == 0 {
            return Err(WindowError::Empty);
        }
        if physical_start & 0xfff != 0 {
            return Err(WindowError::UnalignedBase);
        }
        physical_start
            .checked_add(length)
            .ok_or(WindowError::Overflow)?;
        let ptr = NonNull::new(virtual_start).ok_or(WindowError::NullBase)?;
        if (virtual_start as usize) & 0xfff != 0 {
            return Err(WindowError::UnalignedVirtual);
        }
        let length_usize = usize::try_from(length).map_err(|_| WindowError::Overflow)?;
        (virtual_start as usize)
            .checked_add(length_usize)
            .ok_or(WindowError::Overflow)?;
        Ok(Self {
            physical_start,
            length,
            virtual_start: ptr,
        })
    }

    pub fn translate_page(&self, physical: u64) -> Result<NonNull<u8>, WindowError> {
        if physical & 0xfff != 0 {
            return Err(WindowError::UnalignedPhysical);
        }
        let end = physical.checked_add(4096).ok_or(WindowError::Overflow)?;
        let window_end = self
            .physical_start
            .checked_add(self.length)
            .ok_or(WindowError::Overflow)?;
        if physical < self.physical_start || end > window_end {
            return Err(WindowError::OutsideWindow);
        }
        let offset =
            usize::try_from(physical - self.physical_start).map_err(|_| WindowError::Overflow)?;
        let base = self.virtual_start.as_ptr();
        let address = (base as usize)
            .checked_add(offset)
            .ok_or(WindowError::Overflow)?;
        if address & 0xfff != 0 {
            return Err(WindowError::UnalignedVirtual);
        }
        NonNull::new(address as *mut u8).ok_or(WindowError::NullBase)
    }
}
