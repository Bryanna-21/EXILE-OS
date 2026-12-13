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
