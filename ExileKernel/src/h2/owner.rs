//! Logical owner labels for physical allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOwner {
    Kernel,
    PageTable,
    Process(u64),
    Dma,
    Cache,
    Device(u32),
}
