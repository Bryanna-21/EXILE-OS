//! Admission proof built only from a live I1 reservation handle and its checked descriptor.
use crate::{
    e2::device_id::DeviceId,
    i1::{
        reservation::ReservationHandle,
        resource::ResourceDescriptor,
        types::HolderId,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionError {
    DeviceMismatch,
    InvalidDescriptor,
}

pub struct DeviceAdmission {
    handle: ReservationHandle,
    descriptor: ResourceDescriptor,
}

impl DeviceAdmission {
    pub fn from_i1(
        handle: ReservationHandle,
        descriptor: ResourceDescriptor,
    ) -> Result<Self, AdmissionError> {
        if handle.device() != descriptor.owner() {
            return Err(AdmissionError::DeviceMismatch);
        }
        descriptor
            .revalidate()
            .map_err(|_| AdmissionError::InvalidDescriptor)?;
        Ok(Self { handle, descriptor })
    }

    pub const fn device(&self) -> DeviceId {
        self.handle.device()
    }

    pub const fn holder(&self) -> HolderId {
        self.handle.holder()
    }

    pub const fn descriptor(&self) -> &ResourceDescriptor {
        &self.descriptor
    }

    pub fn reservation_id(&self) -> crate::i1::types::ResourceId {
        self.handle.id()
    }

    pub fn into_handle(self) -> ReservationHandle {
        self.handle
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

    fn device(generation: u32) -> DeviceId {
        DeviceId::new(BusKind::Pci, 0, 0x100, generation).unwrap()
    }

    fn admission(
        handle_device: DeviceId,
        descriptor_device: DeviceId,
    ) -> Result<DeviceAdmission, AdmissionError> {
        let holder = HolderId::new(7).unwrap();
        let descriptor = ResourceDescriptor::new(
            descriptor_device,
            ResourceKind::Mmio64,
            0xfee0_0000,
            0x1000,
            false,
            Some(0),
            0x1000,
        )
        .unwrap();
        let handle = ReservationHandle {
            tag: 1,
            id: ResourceId {
                slot: 0,
                generation: Generation::FIRST,
            },
            device: handle_device,
            holder,
        };
        DeviceAdmission::from_i1(handle, descriptor)
    }

    #[test]
    fn admission_requires_matching_i1_handle_identity() {
        let id = device(1);
        let proof = admission(id, id).unwrap();
        assert_eq!(proof.device(), id);
        assert_eq!(proof.holder().get(), 7);
        assert_eq!(proof.descriptor().range().start(), 0xfee0_0000);
        assert_eq!(proof.reservation_id().slot(), 0);
    }

    #[test]
    fn mismatched_i1_handle_and_descriptor_are_rejected() {
        assert!(matches!(
            admission(device(1), device(2)),
            Err(AdmissionError::DeviceMismatch)
        ));
    }
}
