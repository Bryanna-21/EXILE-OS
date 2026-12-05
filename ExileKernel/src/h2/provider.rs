//! Typed allocation entry points for page tables and kernel mappings.
use super::{constraints::AllocationConstraints, error::H2Error, handle::H2FrameHandle,
    owner::FrameOwner, ownership::H2Memory};
pub struct FrameProvider<'m, 'a, const R: usize, const A: usize, const N: usize> { memory: &'m mut H2Memory<'a, R, A, N> }
impl<'m, 'a, const R: usize, const A: usize, const N: usize> FrameProvider<'m, 'a, R, A, N> {
    pub fn new(memory: &'m mut H2Memory<'a, R, A, N>) -> Self { Self { memory } }
    pub fn page_table(&mut self) -> Result<H2FrameHandle, H2Error> {
        self.memory.allocate(FrameOwner::PageTable, AllocationConstraints::new(1))
    }
    pub fn kernel_mapping(&mut self, pages: u64, alignment: u64) -> Result<H2FrameHandle, H2Error> {
        self.memory.allocate(FrameOwner::Kernel, AllocationConstraints { pages, alignment, max_address: u64::MAX })
    }
}
