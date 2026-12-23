//! Generation-safe K3 scheduler-address-space to D5 process binding.
//!
//! The scheduler carries an AddressSpaceId, while D5 owns the process/address-space object.
//! This bounded registry is the architecture handoff between those existing owners; it does not
//! create a second process table or page-table owner.
use core::cell::UnsafeCell;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::process::ProcHandle;
use crate::thread::AddressSpaceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub id: AddressSpaceId,
    pub cr3: u64,
    pub pid: u64,
    pub space: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Occupied,
    Stale,
    Duplicate,
}

pub struct AddressSpaceRegistry<const N: usize> {
    locked: AtomicBool,
    entries: UnsafeCell<[Option<Binding>; N]>,
}

// SAFETY: every access to entries is serialized by locked.
unsafe impl<const N: usize> Sync for AddressSpaceRegistry<N> {}

struct Guard<'a, const N: usize>(&'a AddressSpaceRegistry<N>);

impl<const N: usize> Drop for Guard<'_, N> {
    fn drop(&mut self) {
        self.0.locked.store(false, Ordering::Release);
    }
}

impl<const N: usize> AddressSpaceRegistry<N> {
    pub const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            entries: UnsafeCell::new([None; N]),
        }
    }

    fn lock(&self) -> Guard<'_, N> {
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            spin_loop();
        }
        Guard(self)
    }

    /// Derives the scheduler identity from the D5 process slot. D5 cannot reuse that slot until
    /// every owned thread has been collected, so a reused ID cannot refer to a live old process.
    pub fn id_for_process(process: ProcHandle) -> Result<AddressSpaceId, Error> {
        let raw = process.index().checked_add(1).ok_or(Error::Invalid)?;
        let id = AddressSpaceId::try_from(raw).map_err(|_| Error::Invalid)?;
        if id == crate::thread::KERNEL_ADDRESS_SPACE || raw > N {
            return Err(Error::Invalid);
        }
        Ok(id)
    }

    pub fn register(&self, binding: Binding) -> Result<(), Error> {
        if binding.id == crate::thread::KERNEL_ADDRESS_SPACE
            || binding.cr3 == 0
            || binding.pid == 0
            || binding.space == 0
        {
            return Err(Error::Invalid);
        }
        let index = usize::from(binding.id - 1);
        if index >= N {
            return Err(Error::Invalid);
        }
        let _guard = self.lock();
        // One D5 process owns each scheduler address-space identity, CR3 and address-space
        // object. Reject aliases before publishing the new binding.
        let entries = unsafe { &mut *self.entries.get() };
        if entries.iter().flatten().any(|other| {
            other.id != binding.id
                && (other.cr3 == binding.cr3
                    || other.pid == binding.pid
                    || other.space == binding.space)
        }) {
            return Err(Error::Duplicate);
        }
        if entries[index].is_some() {
            return Err(Error::Occupied);
        }
        entries[index] = Some(binding);
        Ok(())
    }

    pub fn lookup(&self, id: AddressSpaceId) -> Option<Binding> {
        if id == crate::thread::KERNEL_ADDRESS_SPACE {
            return None;
        }
        let index = usize::from(id - 1);
        if index >= N {
            return None;
        }
        let _guard = self.lock();
        // SAFETY: the registry lock excludes writers for this read.
        unsafe { (&*self.entries.get())[index] }
    }

    pub fn remove_by_space(&self, space: usize) -> Option<Binding> {
        if space == 0 {
            return None;
        }
        let _guard = self.lock();
        // SAFETY: the registry lock excludes concurrent readers and writers.
        let entries = unsafe { &mut *self.entries.get() };
        let index = entries.iter().position(|entry| {
            entry.is_some_and(|binding| binding.space == space)
        })?;
        entries[index].take()
    }

    pub fn live(&self) -> usize {
        let _guard = self.lock();
        // SAFETY: the registry lock excludes writers for this read.
        unsafe { (&*self.entries.get()).iter().flatten().count() }
    }
}

impl<const N: usize> Default for AddressSpaceRegistry<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(id: u16, pid: u64, cr3: u64, space: usize) -> Binding {
        Binding { id, pid, cr3, space }
    }

    #[test]
    fn process_slot_maps_to_non_kernel_scheduler_identity() {
        assert_eq!(
            AddressSpaceRegistry::<4>::id_for_process(ProcHandle::test_handle(0)),
            Ok(1)
        );
        assert_eq!(
            AddressSpaceRegistry::<4>::id_for_process(ProcHandle::test_handle(3)),
            Ok(4)
        );
    }

    #[test]
    fn register_lookup_and_remove_preserve_exact_binding() {
        let registry = AddressSpaceRegistry::<4>::new();
        let first = binding(1, 10, 0x1000, 0xA000);
        assert_eq!(registry.register(first), Ok(()));
        assert_eq!(registry.lookup(1), Some(first));
        assert_eq!(registry.live(), 1);
        assert_eq!(registry.remove_by_space(first.space), Some(first));
        assert_eq!(registry.lookup(1), None);
        assert_eq!(registry.live(), 0);
    }

    #[test]
    fn rejects_duplicate_process_cr3_and_space_aliases() {
        let registry = AddressSpaceRegistry::<4>::new();
        assert_eq!(registry.register(binding(1, 10, 0x1000, 0xA000)), Ok(()));
        assert_eq!(
            registry.register(binding(2, 10, 0x2000, 0xB000)),
            Err(Error::Duplicate)
        );
        assert_eq!(
            registry.register(binding(2, 11, 0x1000, 0xB000)),
            Err(Error::Duplicate)
        );
        assert_eq!(
            registry.register(binding(2, 11, 0x2000, 0xA000)),
            Err(Error::Duplicate)
        );
        assert_eq!(registry.live(), 1);
    }

    #[test]
    fn stale_space_removal_cannot_remove_a_different_process() {
        let registry = AddressSpaceRegistry::<2>::new();
        let current = binding(1, 11, 0x2000, 0xB000);
        assert_eq!(registry.register(current), Ok(()));
        assert_eq!(registry.remove_by_space(0xA000), None);
        assert_eq!(registry.lookup(1), Some(current));
    }

    #[test]
    fn kernel_identity_and_out_of_range_ids_are_never_registered() {
        let registry = AddressSpaceRegistry::<2>::new();
        assert_eq!(
            registry.register(binding(0, 10, 0x1000, 0xA000)),
            Err(Error::Invalid)
        );
        assert_eq!(
            registry.register(binding(3, 10, 0x1000, 0xA000)),
            Err(Error::Invalid)
        );
        assert_eq!(registry.lookup(0), None);
        assert_eq!(registry.lookup(3), None);
    }
}
