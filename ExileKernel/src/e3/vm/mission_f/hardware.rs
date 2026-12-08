//! Bounded volatile page-table backend over an explicitly mapped physical window.
//!
//! Registration is ownership-aware: `TableStore` validates the live `FrameLease`
//! immediately before calling `zero_table_owned`. Raw physical-address registration
//! is rejected. The mapped window must remain valid for this backend's lifetime.
use super::super::backend::{BackendError, PageTableMemory};
use super::super::frame_source::FrameLease;
use super::mapped_window::{MappedPhysicalWindow, WindowError};
use core::{
    ptr,
    sync::atomic::{Ordering, compiler_fence},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareBackendError {
    Window(WindowError),
    Unregistered,
    Duplicate,
    Capacity,
    Index,
    OwnershipRequired,
    PhysicalMismatch,
}

pub struct MappedWindowBackend<const N: usize> {
    window: MappedPhysicalWindow,
    registered: [Option<u64>; N],
}

impl<const N: usize> MappedWindowBackend<N> {
    /// # Safety
    /// `window` must satisfy `MappedPhysicalWindow::new`'s contract (valid, writable,
    /// permanently mapped, matching its physical range), and nothing else may access
    /// the registered table frames except through this backend while they are
    /// registered: the backend performs volatile reads and writes on them.
    pub unsafe fn new(window: MappedPhysicalWindow) -> Self {
        Self {
            window,
            registered: [None; N],
        }
    }

    fn registered_index(&self, physical: u64) -> Result<usize, HardwareBackendError> {
        self.registered
            .iter()
            .position(|entry| *entry == Some(physical))
            .ok_or(HardwareBackendError::Unregistered)
    }

    /// Called by the ownership-aware TableStore after validating the live lease.
    /// FrameLease fields are private, so callers cannot forge a lease from an address.
    /// Freshness is checked by TableStore through its FrameSource immediately before
    /// this call.
    fn register_owned_table(
        &mut self,
        physical: u64,
        lease: FrameLease,
    ) -> Result<(), HardwareBackendError> {
        if physical != lease.physical() {
            return Err(HardwareBackendError::PhysicalMismatch);
        }
        if self.registered.iter().any(|entry| *entry == Some(physical)) {
            return Err(HardwareBackendError::Duplicate);
        }
        let slot = self
            .registered
            .iter()
            .position(Option::is_none)
            .ok_or(HardwareBackendError::Capacity)?;
        let page = self
            .window
            .translate_page(physical)
            .map_err(HardwareBackendError::Window)?;
        // Zero all entries before publishing this frame in the registration ledger.
        let entries = page.as_ptr().cast::<u64>();
        for i in 0..512 {
            // SAFETY: `translate_page` proved `physical` is a 4 KiB-aligned page fully
            // inside the window, which the `MappedPhysicalWindow` contract guarantees is
            // valid for reads and writes; 512 u64 entries fill exactly that page.
            unsafe { ptr::write_volatile(entries.add(i), 0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.registered[slot] = Some(physical);
        Ok(())
    }

    pub fn read_entry(&self, physical: u64, index: usize) -> Result<u64, HardwareBackendError> {
        if index >= 512 {
            return Err(HardwareBackendError::Index);
        }
        self.registered_index(physical)?;
        let page = self
            .window
            .translate_page(physical)
            .map_err(HardwareBackendError::Window)?;
        // SAFETY: the page was translated inside the window and `index < 512`.
        let value = unsafe { ptr::read_volatile(page.as_ptr().cast::<u64>().add(index)) };
        Ok(value)
    }

    pub fn write_entry(
        &mut self,
        physical: u64,
        index: usize,
        value: u64,
    ) -> Result<(), HardwareBackendError> {
        if index >= 512 {
            return Err(HardwareBackendError::Index);
        }
        self.registered_index(physical)?;
        let page = self
            .window
            .translate_page(physical)
            .map_err(HardwareBackendError::Window)?;
        // SAFETY: the page was translated inside the window and `index < 512`.
        unsafe { ptr::write_volatile(page.as_ptr().cast::<u64>().add(index), value) };
        compiler_fence(Ordering::SeqCst);
        Ok(())
    }

    /// Unregisters a table frame after scrubbing it. The caller (`TableStore`) only
    /// releases a table once it is unlinked and flushed; scrubbing additionally makes
    /// sure a frame that returns to the allocator can never be read back as a
    /// plausible page table (stale-entry reuse, or leaking old translations).
    pub fn release_registration(&mut self, physical: u64) -> Result<(), HardwareBackendError> {
        let index = self.registered_index(physical)?;
        let page = self
            .window
            .translate_page(physical)
            .map_err(HardwareBackendError::Window)?;
        let entries = page.as_ptr().cast::<u64>();
        for i in 0..512 {
            // SAFETY: as in `register_owned_table`: a registered table lies fully inside
            // the window, and the frame is still exclusively owned by this backend's
            // caller until the registration is removed below.
            unsafe { ptr::write_volatile(entries.add(i), 0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.registered[index] = None;
        Ok(())
    }

    /// The raw registration entry point is intentionally rejected.
    pub const fn raw_registration_error() -> HardwareBackendError {
        HardwareBackendError::OwnershipRequired
    }
}

impl HardwareBackendError {
    const fn backend(self) -> BackendError {
        match self {
            HardwareBackendError::Window(_) => BackendError::InvalidAddress,
            HardwareBackendError::Unregistered => BackendError::UnknownTable,
            HardwareBackendError::Duplicate => BackendError::DuplicateTable,
            HardwareBackendError::Capacity => BackendError::Capacity,
            HardwareBackendError::Index => BackendError::Index,
            HardwareBackendError::OwnershipRequired => BackendError::OwnershipRequired,
            HardwareBackendError::PhysicalMismatch => BackendError::PhysicalMismatch,
        }
    }
}

impl<const N: usize> MappedWindowBackend<N> {
    pub fn registered_count(&self) -> usize {
        self.registered.iter().flatten().count()
    }
    pub fn is_registered(&self, physical: u64) -> bool {
        self.registered.contains(&Some(physical))
    }
}

impl<const N: usize> PageTableMemory for MappedWindowBackend<N> {
    fn zero_table(&mut self, _physical: u64) -> Result<(), BackendError> {
        // A raw physical address cannot establish frame ownership.
        Err(BackendError::OwnershipRequired)
    }

    fn zero_table_owned(&mut self, physical: u64, lease: FrameLease) -> Result<(), BackendError> {
        self.register_owned_table(physical, lease)
            .map_err(HardwareBackendError::backend)
    }

    fn read_entry(&self, physical: u64, index: usize) -> Result<u64, BackendError> {
        MappedWindowBackend::read_entry(self, physical, index)
            .map_err(HardwareBackendError::backend)
    }

    fn write_entry(&mut self, physical: u64, index: usize, value: u64) -> Result<(), BackendError> {
        MappedWindowBackend::write_entry(self, physical, index, value)
            .map_err(HardwareBackendError::backend)
    }

    /// Infallible form kept for callers that cannot act on a failure. `TableStore`
    /// uses `release_table_checked`, which reports an unregistered frame.
    fn release_table(&mut self, physical: u64) {
        let _ = self.release_registration(physical);
    }

    fn release_table_checked(&mut self, physical: u64) -> Result<(), BackendError> {
        self.release_registration(physical)
            .map_err(HardwareBackendError::backend)
    }
}
