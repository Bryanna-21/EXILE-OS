use super::error::{J1Error, Result};
use crate::g3::interrupt::{VectorLease, VectorPool};
/// Thin adapter over G3's existing bounded vector pool. No second vector inventory is created.
pub struct G3VectorPool<const N: usize> {
    inner: VectorPool<N>,
}
impl<const N: usize> G3VectorPool<N> {
    pub const fn new() -> Self {
        Self {
            inner: VectorPool::new(),
        }
    }
    pub fn allocate(&mut self, holder: u32) -> Result<VectorLease> {
        self.inner.allocate(holder).map_err(J1Error::from)
    }
    pub fn release(&mut self, lease: VectorLease) -> Result<()> {
        self.inner.release(lease).map_err(J1Error::from)
    }
    pub fn owns(&self, lease: VectorLease) -> bool {
        self.inner.owns(lease)
    }
    pub fn len(&self) -> usize {
        self.inner.len()
    }
}
