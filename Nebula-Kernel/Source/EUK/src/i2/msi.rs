//! MSI backend. Message programming is always behind the I2 hardware authorization gate.
use super::{
    controller::{Capabilities, ControllerBackend, ControllerKind, RoutePlan, RouteRequest},
    error::{I2Error, Result},
    policy::{HardwareAuthorization, HwOp},
    source::InterruptSource,
    trigger::LineMode,
};
use crate::e2::device_id::DeviceId;
use crate::smp::msi::{
    MsiCap, MsiError, MsiMessage, PciConfig, build_message, disable, enable, is_enabled,
};
pub struct MsiBackend<C: PciConfig> {
    device: DeviceId,
    target: Option<(C, MsiCap)>,
}
fn map(e: MsiError) -> I2Error {
    match e {
        MsiError::BadVector => I2Error::ReservedVector,
        MsiError::BadDestination => I2Error::InvalidCpu,
        MsiError::NoMsi | MsiError::MsixOnly | MsiError::NoCapabilityList => I2Error::Unsupported,
        _ => I2Error::ControllerFault,
    }
}
impl<C: PciConfig> MsiBackend<C> {
    pub const fn detached(device: DeviceId) -> Self {
        Self {
            device,
            target: None,
        }
    }
    pub fn attach(device: DeviceId, cfg: C, cap: MsiCap) -> Self {
        Self {
            device,
            target: Some((cfg, cap)),
        }
    }
    pub const fn device(&self) -> DeviceId {
        self.device
    }
    fn message(plan: &RoutePlan) -> Result<(DeviceId, MsiMessage)> {
        match *plan {
            RoutePlan::Msi {
                device,
                address,
                data,
            } => Ok((device, MsiMessage { address, data })),
            _ => Err(I2Error::Unsupported),
        }
    }
}
impl<C: PciConfig> ControllerBackend for MsiBackend<C> {
    fn kind(&self) -> ControllerKind {
        ControllerKind::Msi
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::ROUTE
            .union(Capabilities::MESSAGE)
            .union(Capabilities::AFFINITY)
            .union(Capabilities::PROGRAM)
    }
    fn plan(&self, r: &RouteRequest) -> Result<RoutePlan> {
        let InterruptSource::Msi { device } = r.source else {
            return Err(I2Error::Unsupported);
        };
        if device != self.device {
            return Err(I2Error::DeviceMismatch);
        }
        if r.mode != LineMode::EDGE_HIGH {
            return Err(I2Error::InvalidMode);
        }
        let dest = r.destination.apic_id;
        let msg = build_message(r.vector.raw(), dest, |id| id == dest).map_err(map)?;
        Ok(RoutePlan::Msi {
            device,
            address: msg.address,
            data: msg.data,
        })
    }
    fn apply(&mut self, p: &RoutePlan, a: &HardwareAuthorization) -> Result<()> {
        a.require(HwOp::MessageProgram)?;
        let (d, m) = Self::message(p)?;
        if d != self.device {
            return Err(I2Error::DeviceMismatch);
        }
        let (cfg, cap) = self.target.as_mut().ok_or(I2Error::NotAttached)?;
        enable(cfg, cap, m).map_err(map)?;
        if is_enabled(cfg, cap) {
            Ok(())
        } else {
            Err(I2Error::ControllerFault)
        }
    }
    fn clear(&mut self, p: &RoutePlan, a: &HardwareAuthorization) -> Result<()> {
        a.require(HwOp::MessageProgram)?;
        let (d, _) = Self::message(p)?;
        if d != self.device {
            return Err(I2Error::DeviceMismatch);
        }
        let (cfg, cap) = self.target.as_mut().ok_or(I2Error::NotAttached)?;
        if !is_enabled(cfg, cap) {
            return Ok(());
        }
        disable(cfg, cap).map_err(map)
    }
}
