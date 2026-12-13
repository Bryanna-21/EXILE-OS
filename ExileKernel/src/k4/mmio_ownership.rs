//! MMIO reservation ownership; deliberately does not create a page mapping.
use crate::g2::resource::AddressSpace;
use crate::i1::resource::ResourceDescriptor;
use super::device_admission::{AdmissionError, DeviceAdmission};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MmioOwnershipError { Admission(AdmissionError), NotMmio }

pub struct MmioReservation { admission: DeviceAdmission }
impl MmioReservation {
    pub fn from_admission(admission: DeviceAdmission) -> Result<Self, (MmioOwnershipError, DeviceAdmission)> {
        let descriptor: &ResourceDescriptor = admission.descriptor();
        if !descriptor.kind().is_memory() || descriptor.range().space() != AddressSpace::Mmio {
            return Err((MmioOwnershipError::NotMmio, admission));
        }
        Ok(Self { admission })
    }
    pub const fn device(&self) -> crate::e2::device_id::DeviceId { self.admission.device() }
    pub const fn start(&self) -> u64 { self.admission.descriptor().range().start() }
    pub const fn end(&self) -> u64 { self.admission.descriptor().range().end() }
    pub const fn mapping_permitted(&self) -> bool { false }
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

    fn admission(kind: ResourceKind, start: u64, length: u64, alignment: u64) -> DeviceAdmission {
        let device = DeviceId::new(BusKind::Pci, 0, 0x100, 1).unwrap();
        let holder = HolderId::new(11).unwrap();
        let descriptor = ResourceDescriptor::new(
            device, kind, start, length, false, Some(0), alignment,
        ).unwrap();
        let handle = ReservationHandle {
            tag: 3,
            id: ResourceId { slot: 0, generation: Generation::FIRST },
            device,
            holder,
        };
        DeviceAdmission::from_i1(handle, descriptor).unwrap()
    }

    #[test]
    fn mmio_reservation_never_maps_or_accesses_registers() {
        let reservation = match MmioReservation::from_admission(
            admission(ResourceKind::Mmio64, 0xfee0_0000, 0x1000, 0x1000)
        ) {
            Ok(reservation) => reservation,
            Err(_) => panic!("valid MMIO admission must produce a reservation"),
        };
        assert_eq!(reservation.start(), 0xfee0_0000);
        assert_eq!(reservation.end(), 0xfee0_1000);
        assert!(!reservation.mapping_permitted());
    }

    #[test]
    fn io_port_resource_cannot_be_wrapped_as_mmio() {
        let result = MmioReservation::from_admission(
            admission(ResourceKind::IoPort, 0xc000, 8, 4)
        );
        assert!(matches!(result, Err((MmioOwnershipError::NotMmio, _))));
    }
}
