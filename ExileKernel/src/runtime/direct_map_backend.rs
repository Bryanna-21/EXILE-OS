//! Production E3 page-table backend over the verified U2 direct map.
//!
//! Physical addresses are translated only through the proof returned by a successful
//! U2 activation. A table becomes readable only after TableStore supplies a live
//! FrameLease and this backend zeroes and registers the complete page.
use crate::{
    e3::vm::{
        backend::{BackendError, PageTableMemory},
        frame_source::FrameLease,
    },
    u2::boot_adapter::VerifiedDirectMap,
};
use core::sync::atomic::{compiler_fence, Ordering};

const PAGE_BYTES: u64 = 4096;
const ENTRIES: usize = 512;

pub struct U2DirectMapBackend<const N: usize> {
    direct_map: VerifiedDirectMap,
    registered: [Option<u64>; N],
}

impl<const N: usize> U2DirectMapBackend<N> {
    /// Creates a backend tied to the direct map proven by U2.
    ///
    /// # Safety
    /// Every table frame registered through this backend must remain exclusively
    /// owned by its live FrameLease until release_table_checked succeeds. No other
    /// CPU or subsystem may read or write a registered frame through a direct-map
    /// alias during that interval.
    pub unsafe fn new(direct_map: VerifiedDirectMap) -> Self {
        Self {
            direct_map,
            registered: [None; N],
        }
    }

    pub fn table_count(&self) -> usize {
        self.registered.iter().flatten().count()
    }

    fn registered_index(&self, physical: u64) -> Result<usize, BackendError> {
        self.registered
            .iter()
            .position(|entry| *entry == Some(physical))
            .ok_or(BackendError::UnknownTable)
    }

    fn page_pointer(&self, physical: u64) -> Result<*mut u64, BackendError> {
        if physical & (PAGE_BYTES - 1) != 0 {
            return Err(BackendError::InvalidAddress);
        }
        let virtual_address = self
            .direct_map
            .phys_to_virt(physical, PAGE_BYTES)
            .map_err(|_| BackendError::InvalidAddress)?;
        if virtual_address & (PAGE_BYTES - 1) != 0 {
            return Err(BackendError::InvalidAddress);
        }
        let address =
            usize::try_from(virtual_address).map_err(|_| BackendError::InvalidAddress)?;
        Ok(address as *mut u64)
    }

    fn register_owned_table(
        &mut self,
        physical: u64,
        lease: FrameLease,
    ) -> Result<(), BackendError> {
        if physical != lease.physical() {
            return Err(BackendError::PhysicalMismatch);
        }
        if self.registered.iter().any(|entry| *entry == Some(physical)) {
            return Err(BackendError::DuplicateTable);
        }
        let slot = self
            .registered
            .iter()
            .position(Option::is_none)
            .ok_or(BackendError::Capacity)?;
        let entries = self.page_pointer(physical)?;
        for index in 0..ENTRIES {
            // SAFETY: the U2 proof validates the complete writable physical span;
            // TableStore supplied the matching live lease and this backend's
            // constructor contract excludes concurrent access through aliases.
            unsafe { core::ptr::write_volatile(entries.add(index), 0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.registered[slot] = Some(physical);
        Ok(())
    }
}

impl<const N: usize> PageTableMemory for U2DirectMapBackend<N> {
    fn zero_table(&mut self, _physical: u64) -> Result<(), BackendError> {
        Err(BackendError::OwnershipRequired)
    }

    fn zero_table_owned(
        &mut self,
        physical: u64,
        lease: FrameLease,
    ) -> Result<(), BackendError> {
        self.register_owned_table(physical, lease)
    }

    fn read_entry(&self, table: u64, index: usize) -> Result<u64, BackendError> {
        if index >= ENTRIES {
            return Err(BackendError::Index);
        }
        self.registered_index(table)?;
        let entries = self.page_pointer(table)?;
        // SAFETY: the table is registered and the index is within its 4 KiB page.
        Ok(unsafe { core::ptr::read_volatile(entries.add(index)) })
    }

    fn write_entry(
        &mut self,
        table: u64,
        index: usize,
        value: u64,
    ) -> Result<(), BackendError> {
        if index >= ENTRIES {
            return Err(BackendError::Index);
        }
        self.registered_index(table)?;
        let entries = self.page_pointer(table)?;
        // SAFETY: the table is registered and the index is within its 4 KiB page.
        // Every fallible validation precedes the write, so an error leaves it unchanged.
        unsafe { core::ptr::write_volatile(entries.add(index), value) };
        compiler_fence(Ordering::SeqCst);
        Ok(())
    }

    fn copy_kernel_half(
        &mut self,
        destination_root: u64,
        source_root: u64,
    ) -> Result<(), BackendError> {
        if source_root != self.direct_map.kernel_root() || destination_root == source_root {
            return Err(BackendError::InvalidAddress);
        }
        self.registered_index(destination_root)?;
        let destination = self.page_pointer(destination_root)?;
        let source = self.page_pointer(source_root)?;
        const PRESENT: u64 = 1;
        const USER: u64 = 1 << 2;
        const HUGE: u64 = 1 << 7;
        let mut upper = [0u64; 256];
        for (offset, index) in (256..512).enumerate() {
            // SAFETY: source_root is the U2-verified kernel root and its full PML4
            // page is covered by the activated, writable direct map.
            let value = unsafe { core::ptr::read_volatile(source.add(index)) };
            if value & PRESENT != 0 && (value & USER != 0 || value & HUGE != 0) {
                return Err(BackendError::InvalidAddress);
            }
            upper[offset] = value;
        }
        for index in 256..512 {
            // SAFETY: destination_root is registered and exclusively owned.
            if unsafe { core::ptr::read_volatile(destination.add(index)) } != 0 {
                return Err(BackendError::InvalidAddress);
            }
        }
        for (offset, value) in upper.into_iter().enumerate() {
            // SAFETY: destination_root is a registered, exclusively owned PML4 page.
            unsafe { core::ptr::write_volatile(destination.add(256 + offset), value) };
        }
        compiler_fence(Ordering::SeqCst);
        Ok(())
    }

    fn release_table(&mut self, physical: u64) {
        let _ = self.release_table_checked(physical);
    }

    fn release_table_checked(&mut self, physical: u64) -> Result<(), BackendError> {
        let slot = self.registered_index(physical)?;
        let entries = self.page_pointer(physical)?;
        for index in 0..ENTRIES {
            // SAFETY: the table remains registered and exclusively leased until this
            // zeroing completes; TableStore releases the frame only after this returns.
            unsafe { core::ptr::write_volatile(entries.add(index), 0) };
        }
        compiler_fence(Ordering::SeqCst);
        self.registered[slot] = None;
        Ok(())
    }
}
