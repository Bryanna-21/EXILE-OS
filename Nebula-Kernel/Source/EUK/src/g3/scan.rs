//! Read-only single-function PCI identity and standard-capability discovery.
use super::{
    bdf::Bdf,
    capability::{self, CapabilityList},
    config::{read_header, ConfigRead},
    device::PciDevice,
    driver::DeviceKey,
    Error,
    Result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanResult {
    pub device: PciDevice,
    pub capabilities: CapabilityList,
}

pub fn scan_function<C: ConfigRead>(c: &mut C, bdf: Bdf) -> Result<Option<ScanResult>> {
    let header = read_header(c, bdf)?;
    if header.vendor_id == 0 || header.vendor_id == u16::MAX {
        return Ok(None);
    }

    let capabilities = capability::discover(c, bdf).or_else(|error| {
        if error == Error::CapabilityListAbsent {
            Ok(CapabilityList::empty())
        } else {
            Err(error)
        }
    })?;

    let key = DeviceKey {
        bdf,
        vendor: header.vendor_id,
        device: header.device_id,
        subvendor: header.subsystem_vendor_id,
        subdevice: header.subsystem_id,
        class: header.class_code,
        subclass: header.subclass,
        prog_if: header.programming_interface,
    };

    Ok(Some(ScanResult {
        device: PciDevice {
            key,
            header_type: header.header_type,
            multifunction: header.multifunction,
        },
        capabilities,
    }))
}
