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
