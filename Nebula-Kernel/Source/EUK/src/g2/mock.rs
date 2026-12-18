//! Host-only deterministic hardware-boundary mocks used by G2 tests.
use super::{dma::{DmaAllocation, DmaBackend, DmaBufferError}, mmio::{MmioPageMapper, MmioError}};
use crate::dma::DmaConstraints;

#[derive(Default)]
pub struct MockDma { pub next_cpu: u64, pub next_device: u64, pub fail_allocate: bool, pub fail_zero: bool, pub fail_release: bool, pub misalign_device: bool, pub extra_length: u64, pub released: usize, pub zeroed: usize }
impl DmaBackend for MockDma {
    fn allocate(&mut self, length:u64, c:DmaConstraints)->Result<DmaAllocation,DmaBufferError>{
        if self.fail_allocate { return Err(DmaBufferError::Backend); }
        let mask=c.alignment-1;
        let cpu=self.next_cpu.checked_add(mask).ok_or(DmaBufferError::AddressOverflow)? & !mask;
        let dev=self.next_device.checked_add(mask).ok_or(DmaBufferError::AddressOverflow)? & !mask;
        let allocated_length=length.checked_add(self.extra_length).ok_or(DmaBufferError::AddressOverflow)?;
        self.next_cpu=cpu.checked_add(allocated_length).ok_or(DmaBufferError::AddressOverflow)?;
        let device_address = if self.misalign_device { dev.checked_add(1).ok_or(DmaBufferError::AddressOverflow)? } else { dev };
        self.next_device=device_address.checked_add(allocated_length).ok_or(DmaBufferError::AddressOverflow)?;
        Ok(DmaAllocation{cpu_physical:cpu,device_address,length:allocated_length,token:cpu ^ device_address ^ allocated_length})
    }
    fn zero_cpu_region(&mut self,_:DmaAllocation)->Result<(),DmaBufferError>{if self.fail_zero{return Err(DmaBufferError::ZeroingFailed)}self.zeroed+=1;Ok(())}
    fn release(&mut self,_:DmaAllocation)->Result<(),DmaBufferError>{if self.fail_release{return Err(DmaBufferError::Backend)}self.released+=1;Ok(())}
}

#[derive(Default)]
pub struct MockMapper { pub mapped: [Option<(u64,u64)>; 16], pub fail_at: Option<usize>, pub calls: usize, pub fail_unmap: bool }
impl MmioPageMapper for MockMapper {
    fn map_device_page(&mut self,va:u64,pa:u64)->Result<(),MmioError>{
        if self.fail_at==Some(self.calls){self.calls+=1;return Err(MmioError::Backend)}
        self.calls+=1;
        let slot=self.mapped.iter_mut().find(|x|x.is_none()).ok_or(MmioError::Backend)?;
        *slot=Some((va,pa));Ok(())
    }
    fn unmap_device_page(&mut self,va:u64)->Result<(),MmioError>{
        if self.fail_unmap{return Err(MmioError::Backend)}
        let slot=self.mapped.iter_mut().find(|x|x.is_some_and(|p|p.0==va)).ok_or(MmioError::Backend)?;
        *slot=None;Ok(())
    }
}
