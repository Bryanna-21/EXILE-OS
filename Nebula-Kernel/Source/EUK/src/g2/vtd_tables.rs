//! Ownership-tracked physical pages for Intel VT-d translation structures.
//!
//! This pool allocates, validates, zeroes and accesses physical table pages. It does
//! not program a DRHD or enable translation.
use crate::e3::vm::{
    backend::{BackendError, PageTableMemory},
    frame_source::{FrameLease, FrameSource, FrameSourceError},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtdTablePoolError {
    Capacity,
    InvalidAddressWidth,
    AddressOutOfRange,
    Frame(FrameSourceError),
    Backend(BackendError),
    StaleHandle,
    GenerationExhausted,
}
impl From<FrameSourceError> for VtdTablePoolError {
    fn from(value: FrameSourceError) -> Self { Self::Frame(value) }
}
impl From<BackendError> for VtdTablePoolError {
    fn from(value: BackendError) -> Self { Self::Backend(value) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtdTablePage { slot: u16, generation: u32, physical: u64 }
impl VtdTablePage { pub const fn physical(self) -> u64 { self.physical } }

struct Slot { lease: Option<FrameLease>, generation: u32, registered: bool }

/// Bounded owner of physical table pages.
pub struct VtdTablePool<F, B, const N: usize> {
    frames: F,
    memory: B,
    slots: [Slot; N],
    address_width: u8,
}
impl<F: FrameSource, B: PageTableMemory, const N: usize> VtdTablePool<F, B, N> {
    pub fn new(frames: F, memory: B, address_width: u8) -> Result<Self, VtdTablePoolError> {
        if !(32..=52).contains(&address_width) { return Err(VtdTablePoolError::InvalidAddressWidth); }
        if N > u16::MAX as usize + 1 { return Err(VtdTablePoolError::Capacity); }
        Ok(Self {
            frames, memory,
            slots: core::array::from_fn(|_| Slot { lease: None, generation: 1, registered: false }),
            address_width,
        })
    }
    pub fn live_pages(&self) -> usize {
        self.slots.iter().filter(|slot| slot.lease.is_some()).count()
    }
    pub fn allocate_zeroed(&mut self) -> Result<VtdTablePage, VtdTablePoolError> {
        let index = self.slots.iter().position(|slot| slot.lease.is_none())
            .ok_or(VtdTablePoolError::Capacity)?;
        let lease = self.frames.allocate()?;
        let physical = lease.physical();
        let limit = 1u64 << self.address_width;
        if physical == 0 || physical & 0xfff != 0 || physical >= limit {
            self.frames.release(lease)?;
            return Err(VtdTablePoolError::AddressOutOfRange);
        }
        if !self.frames.validate(lease) {
            self.frames.release(lease)?;
            return Err(VtdTablePoolError::Frame(FrameSourceError::Stale));
        }
        if let Err(error) = self.memory.zero_table_owned(physical, lease) {
            self.frames.release(lease)?;
            return Err(VtdTablePoolError::Backend(error));
        }
        let slot = &mut self.slots[index];
        slot.lease = Some(lease);
        slot.registered = true;
        Ok(VtdTablePage { slot: index as u16, generation: slot.generation, physical })
    }
    fn validate_page(&self, page: VtdTablePage) -> Result<FrameLease, VtdTablePoolError> {
        let slot = self.slots.get(page.slot as usize).ok_or(VtdTablePoolError::StaleHandle)?;
        let lease = slot.lease.ok_or(VtdTablePoolError::StaleHandle)?;
        if slot.generation != page.generation || lease.physical() != page.physical
            || !slot.registered || !self.frames.validate(lease) {
            return Err(VtdTablePoolError::StaleHandle);
        }
        Ok(lease)
    }
    pub fn read_entry(&self, page: VtdTablePage, index: usize) -> Result<u64, VtdTablePoolError> {
        self.validate_page(page)?;
        Ok(self.memory.read_entry(page.physical, index)?)
    }
    pub fn write_entry(&mut self, page: VtdTablePage, index: usize, value: u64) -> Result<(), VtdTablePoolError> {
        self.validate_page(page)?;
        self.memory.write_entry(page.physical, index, value)?;
        Ok(())
    }
    /// Unregisters the CPU access path before returning the physical frame.
    /// Failed releases remain tracked and can be retried.
    pub fn release(&mut self, page: VtdTablePage) -> Result<(), VtdTablePoolError> {
        let index = page.slot as usize;
        let lease = self.validate_page(page)?;
        if self.slots[index].registered {
            self.memory.release_table_checked(page.physical)?;
            self.slots[index].registered = false;
        }
        self.frames.release(lease)?;
        let slot = &mut self.slots[index];
        slot.lease = None;
        slot.generation = slot.generation.checked_add(1).ok_or(VtdTablePoolError::GenerationExhausted)?;
        Ok(())
    }
    pub fn into_parts(self) -> (F, B) { (self.frames, self.memory) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e3::vm::{backend::MockBackend, frame_source::MockFrames};

    #[test]
    fn allocates_zeroes_accesses_and_releases_owned_pages() {
        let frames = MockFrames::<4>::new(0x20_0000);
        let memory = MockBackend::<4>::new();
        let mut pool = VtdTablePool::<_, _, 4>::new(frames, memory, 48).unwrap();
        let page = pool.allocate_zeroed().unwrap();
        assert_eq!(page.physical(), 0x20_0000);
        assert_eq!(pool.live_pages(), 1);
        assert_eq!(pool.read_entry(page, 0), Ok(0));
        pool.write_entry(page, 17, 0x1234_5003).unwrap();
        assert_eq!(pool.read_entry(page, 17), Ok(0x1234_5003));
        pool.release(page).unwrap();
        assert_eq!(pool.live_pages(), 0);
        assert_eq!(pool.read_entry(page, 17), Err(VtdTablePoolError::StaleHandle));
        let (frames, memory) = pool.into_parts();
        assert_eq!(frames.live(), 0);
        assert_eq!(memory.table_count(), 0);
    }

    #[test]
    fn failed_zeroing_returns_frame_to_source() {
        let frames = MockFrames::<2>::new(0x30_0000);
        let mut memory = MockBackend::<2>::new();
        memory.fail_zeroes(0, 1);
        let mut pool = VtdTablePool::<_, _, 2>::new(frames, memory, 48).unwrap();
        assert!(matches!(pool.allocate_zeroed(), Err(VtdTablePoolError::Backend(BackendError::InjectedFailure))));
        assert_eq!(pool.live_pages(), 0);
        let (frames, memory) = pool.into_parts();
        assert_eq!(frames.live(), 0);
        assert_eq!(memory.table_count(), 0);
    }

    #[test]
    fn rejects_frames_outside_address_width() {
        let frames = MockFrames::<2>::new(1u64 << 40);
        let memory = MockBackend::<2>::new();
        let mut pool = VtdTablePool::<_, _, 2>::new(frames, memory, 39).unwrap();
        assert_eq!(pool.allocate_zeroed(), Err(VtdTablePoolError::AddressOutOfRange));
        let (frames, memory) = pool.into_parts();
        assert_eq!(frames.live(), 0);
        assert_eq!(memory.table_count(), 0);
    }

    #[test]
    fn rejects_invalid_width_and_enforces_capacity() {
        let frames = MockFrames::<2>::new(0x40_0000);
        let memory = MockBackend::<2>::new();
        assert!(matches!(VtdTablePool::<_, _, 2>::new(frames, memory, 31), Err(VtdTablePoolError::InvalidAddressWidth)));
        let frames = MockFrames::<2>::new(0x40_0000);
        let memory = MockBackend::<2>::new();
        let mut pool = VtdTablePool::<_, _, 1>::new(frames, memory, 48).unwrap();
        let page = pool.allocate_zeroed().unwrap();
        assert_eq!(pool.allocate_zeroed(), Err(VtdTablePoolError::Capacity));
        pool.release(page).unwrap();
    }
}
