//! MSI-X route planning. The device table is programmed by the I3 source/session layer.
use super::{
    controller::{Capabilities, ControllerBackend, ControllerKind, RoutePlan, RouteRequest},
    error::{I2Error, Result},
    policy::{HardwareAuthorization, HwOp},
    source::InterruptSource,
    trigger::LineMode,
};
use crate::e2::device_id::DeviceId;
pub struct MsixBackend {
    device: DeviceId,
}
impl MsixBackend {
    pub const fn new(device: DeviceId) -> Self {
        Self { device }
    }
    pub const fn device(&self) -> DeviceId {
        self.device
    }
}
impl ControllerBackend for MsixBackend {
    fn kind(&self) -> ControllerKind {
        ControllerKind::Msix
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::ROUTE
            .union(Capabilities::MESSAGE)
            .union(Capabilities::AFFINITY)
    }
    fn plan(&self, r: &RouteRequest) -> Result<RoutePlan> {
        let InterruptSource::Msix { device, entry } = r.source else {
            return Err(I2Error::Unsupported);
        };
        if device != self.device {
            return Err(I2Error::DeviceMismatch);
        }
        if r.destination.apic_id > 0xFE {
            return Err(I2Error::InvalidCpu);
        }
        if r.mode != LineMode::EDGE_HIGH {
            return Err(I2Error::InvalidMode);
        }
        let address = 0xFEE0_0000u64 | ((r.destination.apic_id as u64) << 12);
        Ok(RoutePlan::Msix {
            device,
            entry,
            address,
            data: r.vector.raw() as u32,
        })
    }
    fn apply(&mut self, _: &RoutePlan, a: &HardwareAuthorization) -> Result<()> {
        a.require(HwOp::MessageProgram)?;
        Ok(())
    }
    fn clear(&mut self, _: &RoutePlan, a: &HardwareAuthorization) -> Result<()> {
        a.require(HwOp::MessageProgram)?;
        Ok(())
    }
}
