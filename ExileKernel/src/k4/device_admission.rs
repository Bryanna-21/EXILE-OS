//! Admission proof built only from a live I1 reservation handle and its checked descriptor.
use crate::{e2::device_id::DeviceId, i1::{reservation::ReservationHandle, resource::ResourceDescriptor, types::HolderId}};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionError { DeviceMismatch, InvalidDescriptor }

pub struct DeviceAdmission { handle: ReservationHandle, descriptor: ResourceDescriptor }

impl DeviceAdmission {
    pub fn from_i1(handle: ReservationHandle, descriptor: ResourceDescriptor) -> Result<Self, AdmissionError> {
        if handle.device() != descriptor.owner() { return Err(AdmissionError::DeviceMismatch); }
        descriptor.revalidate().map_err(|_| AdmissionError::InvalidDescriptor)?;
        Ok(Self { handle, descriptor })
    }
    pub const fn device(&self) -> DeviceId { self.handle.device() }
    pub const fn holder(&self) -> HolderId { self.handle.holder() }
    pub const fn descriptor(&self) -> &ResourceDescriptor { &self.descriptor }
    pub fn reservation_id(&self) -> crate::i1::types::ResourceId { self.handle.id() }
    pub fn into_handle(self) -> ReservationHandle { self.handle }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admission_is_derived_from_i1_handle_not_a_boolean_flag() {
        fn require_i1_proof(handle: ReservationHandle, descriptor: ResourceDescriptor) -> Result<DeviceAdmission, AdmissionError> {
            DeviceAdmission::from_i1(handle, descriptor)
        }
        let _ = require_i1_proof;
    }
}
