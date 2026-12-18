//! Device-visible DMA addresses, checked constraints and explicit buffer ownership.
use crate::dma::{DmaConstraints, DmaError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmaDirection { ToDevice, FromDevice, Bidirectional }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmaAllocation { pub cpu_physical: u64, pub device_address: u64, pub length: u64, pub token: u64 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmaBufferError { Backend, Constraints(DmaError), AddressOverflow, InvalidToken, NotOwned, ZeroLength, ShortAllocation, ZeroingFailed, RollbackFailed { allocation: DmaAllocation } }

pub trait DmaBackend {
    fn allocate(&mut self, length: u64, constraints: DmaConstraints) -> Result<DmaAllocation, DmaBufferError>;
    /// Must zero the CPU-visible allocation before it is returned to the caller.
    fn zero_cpu_region(&mut self, allocation: DmaAllocation) -> Result<(), DmaBufferError>;
    fn release(&mut self, allocation: DmaAllocation) -> Result<(), DmaBufferError>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct DmaBuffer { allocation: DmaAllocation, direction: DmaDirection, owned: bool }
impl DmaBuffer {
    pub fn allocate<B: DmaBackend>(backend: &mut B, length: u64, constraints: DmaConstraints, direction: DmaDirection) -> Result<Self, DmaBufferError> {
        if length == 0 { return Err(DmaBufferError::ZeroLength); }
        constraints.validate().map_err(DmaBufferError::Constraints)?;
        let allocation = backend.allocate(length, constraints)?;
        if allocation.token == 0 {
            if backend.release(allocation).is_err() { return Err(DmaBufferError::RollbackFailed { allocation }); }
            return Err(DmaBufferError::InvalidToken);
        }
        if allocation.length < length {
            if backend.release(allocation).is_err() { return Err(DmaBufferError::RollbackFailed { allocation }); }
            return Err(DmaBufferError::ShortAllocation);
        }
        // The backend may return a larger allocation than requested. The buffer
        // exposes allocation.length, so every byte it exposes must satisfy constraints.
        let physical = crate::dma::DmaRegion { physical: allocation.cpu_physical, length: allocation.length };
        let device = crate::dma::DmaRegion { physical: allocation.device_address, length: allocation.length };
        if let Err(error) = constraints.check(physical) {
            if backend.release(allocation).is_err() { return Err(DmaBufferError::RollbackFailed { allocation }); }
            return Err(DmaBufferError::Constraints(error));
        }
        if let Err(error) = constraints.check(device) {
            if backend.release(allocation).is_err() { return Err(DmaBufferError::RollbackFailed { allocation }); }
            return Err(DmaBufferError::Constraints(error));
        }
        if allocation.cpu_physical.checked_add(allocation.length).is_none()
            || allocation.device_address.checked_add(allocation.length).is_none() {
            if backend.release(allocation).is_err() { return Err(DmaBufferError::RollbackFailed { allocation }); }
            return Err(DmaBufferError::AddressOverflow);
        }
        if backend.zero_cpu_region(allocation).is_err() {
            if backend.release(allocation).is_err() { return Err(DmaBufferError::RollbackFailed { allocation }); }
            return Err(DmaBufferError::ZeroingFailed);
        }
        Ok(Self { allocation, direction, owned: true })
    }
    pub const fn cpu_physical(&self) -> u64 { self.allocation.cpu_physical }
    pub const fn device_address(&self) -> u64 { self.allocation.device_address }
    pub const fn length(&self) -> u64 { self.allocation.length }
    pub const fn direction(&self) -> DmaDirection { self.direction }
    pub const fn is_owned(&self) -> bool { self.owned }
    pub fn release<B: DmaBackend>(&mut self, backend: &mut B) -> Result<(), DmaBufferError> {
        if !self.owned { return Err(DmaBufferError::NotOwned); }
        backend.release(self.allocation)?;
        self.owned = false;
        Ok(())
    }
}
