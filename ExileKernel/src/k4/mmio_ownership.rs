//! I1-backed BAR MMIO ownership and mapping through the existing G2/E3 page-table mapper.
//!
//! The production mapper is G2's E3MmioMapper: borrowed physical frames, uncached,
//! supervisor-only, writable and non-executable. This wrapper keeps the I1 reservation
//! alive until every mapped page has been explicitly unmapped.
use super::device_admission::DeviceAdmission;
use crate::{
    g2::{mmio::MmioPageMapper, resource::AddressSpace},
    i1::reservation::ReservationHandle,
};

const PAGE_SIZE: u64 = 4096;
const PHYSICAL_LIMIT: u64 = 1 << 52;
const KERNEL_MMIO_BASE: u64 = 0xffff_8000_0000_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MmioOwnershipError {
    NotMmio,
    UnalignedPhysicalRange,
    InvalidVirtualRange,
    AlreadyMapped,
    NotMapped,
    MappingBackend,
    RollbackFailed { remaining_pages: u64 },
    PartialUnmap { first_remaining_page: u64 },
    StillMapped,
}

#[must_use = "MMIO reservations must be unmapped before their I1 reservation is released"]
pub struct MmioReservation {
    admission: DeviceAdmission,
    virtual_base: Option<u64>,
    mapped_pages: u64,
}

impl MmioReservation {
    pub fn from_admission(
        admission: DeviceAdmission,
    ) -> Result<Self, (MmioOwnershipError, DeviceAdmission)> {
        let descriptor = admission.descriptor();
        let kind = descriptor.kind();
        let range = descriptor.range();
        if !kind.is_memory()
            || !kind.is_bar_backed()
            || range.space() != AddressSpace::Mmio
        {
            return Err((MmioOwnershipError::NotMmio, admission));
        }
        let start = range.start();
        let end = range.end();
        if start & (PAGE_SIZE - 1) != 0
            || end & (PAGE_SIZE - 1) != 0
            || end <= start
            || end > kind.max_end()
            || end > PHYSICAL_LIMIT
        {
            return Err((MmioOwnershipError::UnalignedPhysicalRange, admission));
        }
        Ok(Self {
            admission,
            virtual_base: None,
            mapped_pages: 0,
        })
    }

    pub fn device(&self) -> crate::e2::device_id::DeviceId {
        self.admission.device()
    }

    pub fn start(&self) -> u64 {
        self.admission.descriptor().range().start()
    }

    pub fn end(&self) -> u64 {
        self.admission.descriptor().range().end()
    }

    pub fn virtual_base(&self) -> Option<u64> {
        self.virtual_base
    }

    pub fn mapped_pages(&self) -> u64 {
        self.mapped_pages
    }

    pub fn is_mapped(&self) -> bool {
        self.mapped_pages != 0
    }

    /// Map the complete reserved BAR range into the supervisor high half.
    ///
    /// Partial mappings are rolled back in reverse order. If rollback itself fails,
    /// the exact remaining mapped prefix is retained so unmap can safely be retried.
    pub fn map<M: MmioPageMapper>(
        &mut self,
        mapper: &mut M,
        virtual_base: u64,
    ) -> Result<(), MmioOwnershipError> {
        if self.virtual_base.is_some() || self.mapped_pages != 0 {
            return Err(MmioOwnershipError::AlreadyMapped);
        }
        let length = self.end() - self.start();
        if !valid_kernel_virtual_range(virtual_base, length) {
            return Err(MmioOwnershipError::InvalidVirtualRange);
        }
        self.virtual_base = Some(virtual_base);
        let pages = length / PAGE_SIZE;
        while self.mapped_pages < pages {
            let index = self.mapped_pages;
            let va = virtual_base + index * PAGE_SIZE;
            let pa = self.start() + index * PAGE_SIZE;
            if mapper.map_device_page(va, pa).is_err() {
                while self.mapped_pages > 0 {
                    let undo_index = self.mapped_pages - 1;
                    let undo_va = virtual_base + undo_index * PAGE_SIZE;
                    if mapper.unmap_device_page(undo_va).is_err() {
                        return Err(MmioOwnershipError::RollbackFailed {
                            remaining_pages: self.mapped_pages,
                        });
                    }
                    self.mapped_pages -= 1;
                }
                self.virtual_base = None;
                return Err(MmioOwnershipError::MappingBackend);
            }
            self.mapped_pages += 1;
        }
        Ok(())
    }

    /// Unmap in reverse order. On failure, retain the exact mapped prefix for retry.
    pub fn unmap<M: MmioPageMapper>(
        &mut self,
        mapper: &mut M,
    ) -> Result<(), MmioOwnershipError> {
        if self.mapped_pages == 0 {
            return Err(MmioOwnershipError::NotMapped);
        }
        let Some(virtual_base) = self.virtual_base else {
            return Err(MmioOwnershipError::InvalidVirtualRange);
        };
        while self.mapped_pages > 0 {
            let index = self.mapped_pages - 1;
            let va = virtual_base + index * PAGE_SIZE;
            if mapper.unmap_device_page(va).is_err() {
                return Err(MmioOwnershipError::PartialUnmap {
                    first_remaining_page: index,
                });
            }
            self.mapped_pages -= 1;
        }
        self.virtual_base = None;
        Ok(())
    }

    /// Return the I1 handle only after all mappings have been removed.
    pub fn into_handle(
        self,
    ) -> Result<ReservationHandle, (MmioOwnershipError, Self)> {
        if self.mapped_pages != 0 || self.virtual_base.is_some() {
            return Err((MmioOwnershipError::StillMapped, self));
        }
        Ok(self.admission.into_handle())
    }
}

fn valid_kernel_virtual_range(base: u64, length: u64) -> bool {
    if base < KERNEL_MMIO_BASE || base & (PAGE_SIZE - 1) != 0 || length == 0 {
        return false;
    }
    let Some(last) = base.checked_add(length - 1) else {
        return false;
    };
    is_canonical(base) && is_canonical(last) && last >= KERNEL_MMIO_BASE
}

fn is_canonical(address: u64) -> bool {
    let upper = address >> 48;
    if (address >> 47) & 1 == 0 {
        upper == 0
    } else {
        upper == 0xffff
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        e2::device_id::{BusKind, DeviceId},
        i1::{
            generation::Generation,
            reservation::ReservationHandle,
            resource::ResourceDescriptor,
            resource_kind::ResourceKind,
            types::{HolderId, ResourceId},
        },
    };

    const VA: u64 = 0xffff_8000_1000_0000;
    const PA: u64 = 0xfee0_0000;

    struct FakeMapper {
        entries: [Option<(u64, u64)>; 4],
        len: usize,
        fail_map_at: Option<u64>,
        fail_unmap_at: Option<u64>,
    }

    impl FakeMapper {
        const fn new() -> Self {
            Self {
                entries: [None; 4],
                len: 0,
                fail_map_at: None,
                fail_unmap_at: None,
            }
        }
    }

    impl MmioPageMapper for FakeMapper {
        fn map_device_page(
            &mut self,
            virtual_address: u64,
            physical_address: u64,
        ) -> Result<(), crate::g2::mmio::MmioError> {
            if self.fail_map_at == Some(virtual_address) || self.len == self.entries.len() {
                return Err(crate::g2::mmio::MmioError::Backend);
            }
            self.entries[self.len] = Some((virtual_address, physical_address));
            self.len += 1;
            Ok(())
        }

        fn unmap_device_page(&mut self, virtual_address: u64) -> Result<(), crate::g2::mmio::MmioError> {
            if self.fail_unmap_at == Some(virtual_address) {
                return Err(crate::g2::mmio::MmioError::Backend);
            }
            let Some(index) = (0..self.len)
                .find(|i| self.entries[*i].is_some_and(|(va, _)| va == virtual_address))
            else {
                return Err(crate::g2::mmio::MmioError::Backend);
            };
            for i in index..self.len - 1 {
                self.entries[i] = self.entries[i + 1];
            }
            self.len -= 1;
            self.entries[self.len] = None;
            Ok(())
        }
    }

    fn admission(
        kind: ResourceKind,
        start: u64,
        length: u64,
        alignment: u64,
    ) -> DeviceAdmission {
        let device = DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap();
        let holder = HolderId::new(11).unwrap();
        let descriptor = ResourceDescriptor::new(
            device,
            kind,
            start,
            length,
            false,
            if kind.is_bar_backed() { Some(0) } else { None },
            alignment,
        )
        .unwrap();
        let handle = ReservationHandle {
            tag: 3,
            id: ResourceId {
                slot: 0,
                generation: Generation::FIRST,
            },
            device,
            holder,
        };
        DeviceAdmission::from_i1(handle, descriptor).unwrap()
    }

    fn release(reservation: MmioReservation) -> ReservationHandle {
        match reservation.into_handle() {
            Ok(handle) => handle,
            Err(_) => panic!("unmapped MMIO reservation must return its I1 handle"),
        }
    }

    #[test]
    fn admitted_bar_maps_uncached_supervisor_pages_and_holds_i1_until_unmap() {
        let mut reservation = MmioReservation::from_admission(admission(
            ResourceKind::Mmio64,
            PA,
            0x2000,
            0x1000,
        ))
        .unwrap_or_else(|_| panic!("valid BAR admission rejected"));
        let mut mapper = FakeMapper::new();
        assert_eq!(reservation.device(), DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap());
        assert_eq!(reservation.start(), PA);
        assert_eq!(reservation.end(), PA + 0x2000);
        assert!(!reservation.is_mapped());
        assert_eq!(reservation.unmap(&mut mapper), Err(MmioOwnershipError::NotMapped));
        reservation.map(&mut mapper, VA).unwrap();
        assert_eq!(reservation.map(&mut mapper, VA), Err(MmioOwnershipError::AlreadyMapped));
        assert!(reservation.is_mapped());
        assert_eq!(reservation.mapped_pages(), 2);
        assert_eq!(reservation.virtual_base(), Some(VA));
        assert_eq!(mapper.entries[0], Some((VA, PA)));
        assert_eq!(mapper.entries[1], Some((VA + PAGE_SIZE, PA + PAGE_SIZE)));

        let (error, mut reservation) = match reservation.into_handle() {
            Err(value) => value,
            Ok(_) => panic!("I1 handle must remain held while MMIO is mapped"),
        };
        assert_eq!(error, MmioOwnershipError::StillMapped);
        reservation.unmap(&mut mapper).unwrap();
        assert_eq!(mapper.len, 0);
        assert_eq!(reservation.mapped_pages(), 0);
        let handle = release(reservation);
        assert_eq!(handle.device(), DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap());
    }

    #[test]
    fn failed_mapping_rolls_back_and_retains_partial_cleanup_for_retry() {
        let mut reservation = MmioReservation::from_admission(admission(
            ResourceKind::Mmio64,
            PA,
            0x2000,
            0x1000,
        ))
        .unwrap_or_else(|_| panic!("valid BAR admission rejected"));
        let mut mapper = FakeMapper::new();
        mapper.fail_map_at = Some(VA + PAGE_SIZE);
        mapper.fail_unmap_at = Some(VA);
        assert_eq!(
            reservation.map(&mut mapper, VA),
            Err(MmioOwnershipError::RollbackFailed { remaining_pages: 1 })
        );
        assert_eq!(reservation.mapped_pages(), 1);
        mapper.fail_unmap_at = None;
        reservation.unmap(&mut mapper).unwrap();
        assert_eq!(mapper.len, 0);
        let _handle = release(reservation);
    }

    #[test]
    fn partial_unmap_keeps_the_remaining_mapping_for_retry() {
        let mut reservation = MmioReservation::from_admission(admission(
            ResourceKind::Mmio64,
            PA,
            0x2000,
            0x1000,
        ))
        .unwrap_or_else(|_| panic!("valid BAR admission rejected"));
        let mut mapper = FakeMapper::new();
        reservation.map(&mut mapper, VA).unwrap();
        mapper.fail_unmap_at = Some(VA + PAGE_SIZE);
        assert_eq!(
            reservation.unmap(&mut mapper),
            Err(MmioOwnershipError::PartialUnmap {
                first_remaining_page: 1
            })
        );
        assert_eq!(reservation.mapped_pages(), 2);
        mapper.fail_unmap_at = None;
        reservation.unmap(&mut mapper).unwrap();
        assert_eq!(mapper.len, 0);
        let _handle = release(reservation);
    }

    #[test]
    fn mapping_backend_failure_with_successful_rollback_restores_reservation() {
        let mut reservation = MmioReservation::from_admission(admission(
            ResourceKind::Mmio64,
            PA,
            0x2000,
            0x1000,
        ))
        .unwrap_or_else(|_| panic!("valid BAR admission rejected"));
        let mut mapper = FakeMapper::new();
        mapper.fail_map_at = Some(VA + PAGE_SIZE);
        assert_eq!(
            reservation.map(&mut mapper, VA),
            Err(MmioOwnershipError::MappingBackend)
        );
        assert_eq!(reservation.mapped_pages(), 0);
        assert_eq!(reservation.virtual_base(), None);
        assert_eq!(mapper.len, 0);
        let _handle = release(reservation);
    }

    #[test]
    fn io_ports_and_expansion_roms_are_not_mappable_mmio() {
        let io = MmioReservation::from_admission(admission(ResourceKind::IoPort, 0xc000, 8, 4));
        assert!(matches!(io, Err((MmioOwnershipError::NotMmio, _))));
        let rom = MmioReservation::from_admission(admission(
            ResourceKind::ExpansionRom,
            0xc000_0000,
            0x1000,
            0x1000,
        ));
        assert!(matches!(rom, Err((MmioOwnershipError::NotMmio, _))));
    }

    #[test]
    fn unaligned_physical_and_user_or_noncanonical_virtual_ranges_are_rejected() {
        let unaligned = MmioReservation::from_admission(admission(
            ResourceKind::Mmio64,
            PA + 8,
            0x1000,
            8,
        ));
        assert!(matches!(
            unaligned,
            Err((MmioOwnershipError::UnalignedPhysicalRange, _))
        ));

        let mut reservation = MmioReservation::from_admission(admission(
            ResourceKind::Mmio64,
            PA,
            0x1000,
            0x1000,
        ))
        .unwrap_or_else(|_| panic!("valid BAR admission rejected"));
        let mut mapper = FakeMapper::new();
        assert_eq!(
            reservation.map(&mut mapper, 0x4000),
            Err(MmioOwnershipError::InvalidVirtualRange)
        );
        assert_eq!(
            reservation.map(&mut mapper, 0xffff_0000_0000_0000),
            Err(MmioOwnershipError::InvalidVirtualRange)
        );
        assert_eq!(reservation.mapped_pages(), 0);
        let _handle = release(reservation);
    }
}
