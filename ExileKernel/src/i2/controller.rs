use super::{
    destination::Destination,
    error::{I2Error, Result},
    policy::HardwareAuthorization,
    route::Vector,
    source::InterruptSource,
    trigger::LineMode,
};
use crate::e2::device_id::DeviceId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerKind {
    Pic,
    IoApic,
    Msi,
    Msix,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities(pub u32);
impl Capabilities {
    pub const ROUTE: Self = Self(1);
    pub const MESSAGE: Self = Self(2);
    pub const AFFINITY: Self = Self(4);
    pub const PROGRAM: Self = Self(8);
    pub const fn union(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteRequest {
    pub source: InterruptSource,
    pub mode: LineMode,
    pub destination: Destination,
    pub vector: Vector,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutePlan {
    IoApic {
        gsi: u32,
        lo: u32,
        hi: u32,
    },
    Pic {
        irq: u8,
        vector: u8,
    },
    Msi {
        device: DeviceId,
        address: u64,
        data: u32,
    },
    Msix {
        device: DeviceId,
        entry: u16,
        address: u64,
        data: u32,
    },
}
pub trait ControllerBackend {
    fn kind(&self) -> ControllerKind;
    fn capabilities(&self) -> Capabilities;
    fn plan(&self, request: &RouteRequest) -> Result<RoutePlan>;
    fn apply(&mut self, plan: &RoutePlan, auth: &HardwareAuthorization) -> Result<()>;
    fn clear(&mut self, plan: &RoutePlan, auth: &HardwareAuthorization) -> Result<()>;
    fn mask(&mut self, _plan: &RoutePlan, _auth: &HardwareAuthorization) -> Result<()> {
        Err(I2Error::Unsupported)
    }
    fn unmask(&mut self, _plan: &RoutePlan, _auth: &HardwareAuthorization) -> Result<()> {
        Err(I2Error::Unsupported)
    }
}
pub struct UnsupportedBackend(pub ControllerKind);
impl ControllerBackend for UnsupportedBackend {
    fn kind(&self) -> ControllerKind {
        self.0
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities(0)
    }
    fn plan(&self, _: &RouteRequest) -> Result<RoutePlan> {
        Err(I2Error::Unsupported)
    }
    fn apply(&mut self, _: &RoutePlan, _: &HardwareAuthorization) -> Result<()> {
        Err(I2Error::Unsupported)
    }
    fn clear(&mut self, _: &RoutePlan, _: &HardwareAuthorization) -> Result<()> {
        Err(I2Error::Unsupported)
    }
}
pub fn kind_for(source: &InterruptSource, io_apic_present: bool) -> ControllerKind {
    match source {
        InterruptSource::Legacy { .. } => ControllerKind::Pic,
        InterruptSource::Gsi { .. } => {
            let _ = io_apic_present;
            ControllerKind::IoApic
        }
        InterruptSource::Msi { .. } => ControllerKind::Msi,
        InterruptSource::Msix { .. } => ControllerKind::Msix,
    }
}
