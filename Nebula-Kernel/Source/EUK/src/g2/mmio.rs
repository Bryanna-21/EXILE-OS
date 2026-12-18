//! Non-executable MMIO mapping requests and the real E3 PageTableVm adapter.
use crate::e3::vm::{PageTableVm, VmError};
use crate::e3::vm::backend::PageTableMemory;
use crate::e3::vm::frame_source::FrameSource;
use crate::e3::vm::tlb::TlbInvalidator;
use crate::e3::vm::entry::UncachedPatConfigured;
use crate::page_perms::Perms;
use super::resource::AddressSpace;
use super::registry::ResourceLease;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MmioError { WrongResourceType, UnalignedVirtualBase, ZeroLength, Overflow, NonCanonical, Backend, AlreadyMapped, NotMapped, RollbackFailed { remaining_pages: u64 }, PartialUnmap { first_remaining_page: u64 } }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MmioRequest { pub physical: u64, pub virtual_base: u64, pub length: u64 }
#[derive(Debug)]
pub struct MmioMapping { virtual_base: u64, mapped_virtual: u64, mapped_physical: u64, mapped_length: u64, view_offset: u64, requested_length: u64, lease: ResourceLease, mapped_pages: u64 }
impl MmioMapping {
    pub const fn virtual_base(&self) -> u64 { self.virtual_base }
    pub const fn mapped_virtual(&self) -> u64 { self.mapped_virtual }
    pub const fn mapped_physical(&self) -> u64 { self.mapped_physical }
    pub const fn mapped_length(&self) -> u64 { self.mapped_length }
    pub const fn view_offset(&self) -> u64 { self.view_offset }
    pub const fn requested_length(&self) -> u64 { self.requested_length }
    pub const fn lease(&self) -> ResourceLease { self.lease }
    /// Number of pages currently mapped by this mapping handle. A nonzero value
    /// means mapping is active or cleanup remains pending and can be retried.
    pub const fn mapped_pages(&self) -> u64 { self.mapped_pages }
    pub const fn is_mapped(&self) -> bool { self.mapped_pages != 0 }
}

impl MmioRequest {
    pub fn validate(self, lease: ResourceLease) -> Result<MmioMapping, MmioError> {
        let resource = lease.range();
        if resource.validate().is_err() || resource.space != AddressSpace::Mmio || self.length == 0 || self.length > resource.len() { return Err(MmioError::WrongResourceType); }
        if self.physical < resource.start || self.physical.checked_add(self.length).is_none_or(|e| e > resource.end) { return Err(MmioError::Overflow); }
        if self.virtual_base & 0xfff != 0 { return Err(MmioError::UnalignedVirtualBase); }
        let phys_page = self.physical & !0xfff;
        let offset = self.physical - phys_page;
        let total = offset.checked_add(self.length).ok_or(MmioError::Overflow)?;
        let mapped_length = total.checked_add(0xfff).ok_or(MmioError::Overflow)? & !0xfff;
        let virtual_end = self.virtual_base.checked_add(mapped_length).ok_or(MmioError::Overflow)?;
        let physical_end = phys_page.checked_add(mapped_length).ok_or(MmioError::Overflow)?;
        if phys_page < resource.start || physical_end > resource.end { return Err(MmioError::WrongResourceType); }
        let start = crate::virt_addr::VirtAddr::new(self.virtual_base).map_err(|_| MmioError::NonCanonical)?;
        if !crate::virt_addr::VirtAddr::new(virtual_end - 1).is_ok() || crate::virt_addr::VirtRange::from_len(start, mapped_length).is_err() { return Err(MmioError::NonCanonical); }
        if physical_end > (1u64 << 52) { return Err(MmioError::Overflow); }
        Ok(MmioMapping { virtual_base: self.virtual_base, mapped_virtual: self.virtual_base, mapped_physical: phys_page, mapped_length, view_offset: offset, requested_length: self.length, lease, mapped_pages: 0 })
    }
}

pub trait MmioPageMapper {
    /// On success, the page is mapped. On error, the backend must either leave it
    /// unmapped or retain enough internal state to make a later unmap safe.
    fn map_device_page(&mut self, virtual_address: u64, physical_address: u64) -> Result<(), MmioError>;
    fn unmap_device_page(&mut self, virtual_address: u64) -> Result<(), MmioError>;
}

/// Maps an already-reserved BAR range. Partial mappings are rolled back in reverse order.
fn validate_mapping(mapping: &MmioMapping) -> Result<(), MmioError> {
    if mapping.mapped_length == 0 || mapping.requested_length == 0
        || mapping.mapped_virtual & 0xfff != 0 || mapping.mapped_physical & 0xfff != 0
        || mapping.mapped_length & 0xfff != 0 || mapping.virtual_base != mapping.mapped_virtual
        || mapping.view_offset >= 4096
        || mapping.view_offset.checked_add(mapping.requested_length).is_none_or(|n| n > mapping.mapped_length)
        || mapping.mapped_physical.checked_add(mapping.mapped_length).is_none_or(|e| e > (1u64 << 52))
        || mapping.mapped_pages > mapping.mapped_length / 4096
    { return Err(MmioError::Overflow); }
    let resource = mapping.lease.range();
    if resource.validate().is_err() || resource.space != AddressSpace::Mmio
        || mapping.mapped_physical < resource.start
        || mapping.mapped_physical.checked_add(mapping.mapped_length).is_none_or(|e| e > resource.end)
    { return Err(MmioError::WrongResourceType); }
    let start = crate::virt_addr::VirtAddr::new(mapping.mapped_virtual).map_err(|_| MmioError::NonCanonical)?;
    crate::virt_addr::VirtRange::from_len(start, mapping.mapped_length).map_err(|_| MmioError::NonCanonical)?;
    Ok(())
}

pub fn map_mmio<M: MmioPageMapper>(mapper: &mut M, mapping: &mut MmioMapping) -> Result<(), MmioError> {
    validate_mapping(mapping)?;
    if mapping.mapped_pages != 0 { return Err(MmioError::AlreadyMapped); }
    let pages = mapping.mapped_length / 4096;
    while mapping.mapped_pages < pages {
        let index = mapping.mapped_pages;
        let va = mapping.mapped_virtual.checked_add(index * 4096).ok_or(MmioError::Overflow)?;
        let pa = mapping.mapped_physical.checked_add(index * 4096).ok_or(MmioError::Overflow)?;
        if mapper.map_device_page(va, pa).is_err() {
            // Roll back in reverse order. If rollback itself fails, the mapping
            // handle retains the exact still-mapped prefix for a later unmap retry.
            while mapping.mapped_pages > 0 {
                let undo_index = mapping.mapped_pages - 1;
                let undo = mapping.mapped_virtual + undo_index * 4096;
                if mapper.unmap_device_page(undo).is_err() {
                    return Err(MmioError::RollbackFailed { remaining_pages: mapping.mapped_pages });
                }
                mapping.mapped_pages -= 1;
            }
            return Err(MmioError::Backend);
        }
        mapping.mapped_pages += 1;
    }
    Ok(())
}
pub fn unmap_mmio<M: MmioPageMapper>(mapper: &mut M, mapping: &mut MmioMapping) -> Result<(), MmioError> {
    validate_mapping(mapping)?;
    if mapping.mapped_pages == 0 { return Err(MmioError::NotMapped); }
    // Reverse order preserves a contiguous mapped prefix if an unmap fails. The
    // same handle can then retry cleanup without guessing which pages remain.
    while mapping.mapped_pages > 0 {
        let index = mapping.mapped_pages - 1;
        let va = mapping.mapped_virtual + index * 4096;
        if mapper.unmap_device_page(va).is_err() {
            return Err(MmioError::PartialUnmap { first_remaining_page: index });
        }
        mapping.mapped_pages -= 1;
    }
    Ok(())
}

/// Adapter to the repository's actual E3 page-table implementation. MMIO is supervisor,
/// writable, readable and NX; the physical BAR frames are borrowed, never returned to RAM.
pub struct E3MmioMapper<'a, F, B, T, const TABLES: usize, const MAPS: usize>
where F: FrameSource, B: PageTableMemory, T: TlbInvalidator {
    vm: &'a mut PageTableVm<F, B, T, TABLES, MAPS>,
    _pat: UncachedPatConfigured,
}
impl<'a, F, B, T, const TABLES: usize, const MAPS: usize> E3MmioMapper<'a, F, B, T, TABLES, MAPS>
where F: FrameSource, B: PageTableMemory, T: TlbInvalidator {
    pub fn new(vm: &'a mut PageTableVm<F, B, T, TABLES, MAPS>, pat: UncachedPatConfigured) -> Self { Self { vm, _pat: pat } }
}
impl<F, B, T, const TABLES: usize, const MAPS: usize> MmioPageMapper for E3MmioMapper<'_, F, B, T, TABLES, MAPS>
where F: FrameSource, B: PageTableMemory, T: TlbInvalidator {
    fn map_device_page(&mut self, va: u64, pa: u64) -> Result<(), MmioError> {
        self.vm.map_4k_device(va, pa, Perms { read: true, write: true, execute: false, user: false }, crate::e3::vm::MapOwnership::Borrowed, &self._pat).map_err(|_: VmError| MmioError::Backend)
    }
    fn unmap_device_page(&mut self, va: u64) -> Result<(), MmioError> {
        self.vm.unmap_4k(va).map(|_| ()).map_err(|_: VmError| MmioError::Backend)
    }
}
