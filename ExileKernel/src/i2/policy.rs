use super::{
    controller::ControllerKind,
    error::{I2Error, Result},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwOp {
    PlanInterrupt,
    RouteProgram,
    RouteClear,
    MessageProgram,
    PicProgram,
    ApicMmio,
}
pub trait HardwareGate {
    fn permit(&self, op: HwOp) -> bool;
}
pub struct G3Gate;
impl HardwareGate for G3Gate {
    fn permit(&self, op: HwOp) -> bool {
        let operation = match op {
            HwOp::PlanInterrupt => crate::g3::policy::Operation::PlanInterrupt,
            HwOp::MessageProgram => crate::g3::policy::Operation::ProgramMsi,
            HwOp::PicProgram => crate::g3::policy::Operation::PortIo,
            HwOp::ApicMmio | HwOp::RouteProgram | HwOp::RouteClear => {
                crate::g3::policy::Operation::MapMmio
            }
        };
        crate::g3::policy::authorize(operation).is_ok()
    }
}
pub fn authorize_planning() -> Result<()> {
    crate::g3::policy::authorize(crate::g3::policy::Operation::PlanInterrupt)
        .map_err(|_| I2Error::PolicyDenied)
}
#[derive(Clone, Copy)]
pub struct HardwareAuthorization {
    op: HwOp,
}
impl HardwareAuthorization {
    pub fn request<G: HardwareGate + ?Sized>(gate: &G, op: HwOp) -> Result<Self> {
        if gate.permit(op) {
            Ok(Self { op })
        } else {
            Err(I2Error::PolicyDenied)
        }
    }
    pub fn require(&self, op: HwOp) -> Result<()> {
        if self.op == op {
            Ok(())
        } else {
            Err(I2Error::PolicyDenied)
        }
    }
}
pub fn hw_op_for(kind: ControllerKind) -> HwOp {
    match kind {
        ControllerKind::Pic => HwOp::PicProgram,
        ControllerKind::IoApic => HwOp::ApicMmio,
        ControllerKind::Msi | ControllerKind::Msix => HwOp::MessageProgram,
    }
}
