//! E3-facing adapter for H2-owned physical frames.
//! This adapter is opt-in: it does not activate a new page-table root or alter CR3 policy.
use crate::h2::{constraints::AllocationConstraints, error::H2Error, handle::H2FrameHandle,
    owner::FrameOwner, ownership::H2Memory, pin::PinGuard};

pub struct H2VmFrameProvider<'m, 'a, const R: usize, const A: usize, const N: usize> {
    memory: &'m mut H2Memory<'a, R, A, N>,
}
impl<'m, 'a, const R: usize, const A: usize, const N: usize> H2VmFrameProvider<'m, 'a, R, A, N> {
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>) -> Self { Self { memory } }
    pub fn allocate_page_table(&mut self) -> Result<H2FrameHandle, H2Error> {
        self.memory.allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
    }
    pub fn allocate_process(&mut self, process: u64, pages: u64) -> Result<H2FrameHandle, H2Error> {
        self.memory.allocate(FrameOwner::Process(process), AllocationConstraints::new(pages))
    }
    pub fn retain(&mut self, handle: &H2FrameHandle) -> Result<H2FrameHandle, H2Error> { self.memory.retain(handle) }
    pub fn pin(&mut self, handle: &H2FrameHandle) -> Result<PinGuard, H2Error> { self.memory.pin(handle) }
    pub fn release(&mut self, handle: &mut H2FrameHandle) -> Result<(), H2Error> { self.memory.release(handle) }
    pub fn unpin(&mut self, pin: &mut PinGuard) -> Result<(), H2Error> { self.memory.unpin(pin) }
    pub fn audit(&self) -> Result<(), H2Error> { self.memory.audit() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_alloc::{FrameAllocator, FrameRange};

    fn allocator() -> FrameAllocator<8, 32> {
        let mut a = FrameAllocator::new();
        a.add_range(FrameRange::new(0x20_0000, 16).unwrap())
            .unwrap();
        a
    }

    #[test]
    fn typed_allocations_carry_their_owner_and_round_trip() {
        let mut a = allocator();
        let before = a.free_pages();
        let mut m = H2Memory::<8, 32, 16>::new(&mut a);
        let mut p = H2VmFrameProvider::new(&mut m);
        let mut table = p.allocate_page_table().unwrap();
        let mut data = p.allocate_process(5, 2).unwrap();
        assert_eq!(table.pages(), 1);
        assert_eq!(data.pages(), 2);
        let mut shared = p.retain(&table).unwrap();
        let mut pin = p.pin(&data).unwrap();
        p.release(&mut table).unwrap();
        assert!(!table.is_active());
        p.release(&mut shared).unwrap();
        p.release(&mut data).unwrap();
        p.audit().unwrap();
        p.unpin(&mut pin).unwrap();
        p.audit().unwrap();
        m.shutdown().unwrap();
        assert_eq!(
            a.free_pages(),
            before,
            "pinned frame returned only after unpin"
        );
    }

    #[test]
    fn a_released_handle_cannot_be_released_or_pinned_again() {
        let mut a = allocator();
        let mut m = H2Memory::<8, 32, 16>::new(&mut a);
        let mut p = H2VmFrameProvider::new(&mut m);
        let mut h = p.allocate_page_table().unwrap();
        p.release(&mut h).unwrap();
        assert_eq!(p.release(&mut h), Err(H2Error::StaleHandle));
        assert_eq!(p.pin(&h).err(), Some(H2Error::StaleHandle));
        assert_eq!(p.retain(&h).err(), Some(H2Error::StaleHandle));
        m.shutdown().unwrap();
    }
}
