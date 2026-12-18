#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLimits {
    pub cpu_ticks: u64,
    pub memory_pages: u32,
    pub handles: u16,
    pub ipc_bytes: u32,
}
impl ResourceLimits {
    pub const fn new(cpu_ticks: u64, memory_pages: u32, handles: u16, ipc_bytes: u32) -> Self {
        Self {
            cpu_ticks,
            memory_pages,
            handles,
            ipc_bytes,
        }
    }
    pub const fn zero() -> Self {
        Self::new(0, 0, 0, 0)
    }
}
