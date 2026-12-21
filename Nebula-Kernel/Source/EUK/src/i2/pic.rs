//! Policy-only legacy PIC metadata. Hardware operations remain in the existing pic backend.
use super::error::{I2Error, Result};
use crate::nebula_interrupt_contract::{ControllerCapabilities, ControllerError, ControllerKind, InterruptController};
pub use crate::nebula_interrupt_contract::{CASCADE, IRQ_COUNT};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PicLine {
    pub irq: u8,
    pub masked: bool,
}
pub fn validate_irq(irq: u8) -> Result<()> {
    if irq >= IRQ_COUNT || irq == CASCADE {
        Err(I2Error::InvalidSource)
    } else {
        Ok(())
    }
}

/// Adapter over the existing 8259 driver. The caller supplies an initialized PIC; this
/// layer never constructs privileged port access or changes the boot path.
pub struct PicBackend<P: crate::pic::PortIo>(pub crate::pic::Pic<P>);
impl<P: crate::pic::PortIo> super::controller::ControllerBackend for PicBackend<P> {
    fn kind(&self) -> super::controller::ControllerKind {
        super::controller::ControllerKind::Pic
    }
    fn capabilities(&self) -> super::controller::Capabilities {
        super::controller::Capabilities::ROUTE.union(super::controller::Capabilities::PROGRAM)
    }
    fn plan(
        &self,
        r: &super::controller::RouteRequest,
    ) -> super::error::Result<super::controller::RoutePlan> {
        let super::source::InterruptSource::Legacy { irq } = r.source else {
            return Err(super::error::I2Error::Unsupported);
        };
        if irq >= 16 || r.mode != super::trigger::LineMode::EDGE_HIGH || r.destination.cpu != 0 {
            return Err(super::error::I2Error::InvalidMode);
        }
        let vector = self
            .0
            .base()
            .checked_add(irq)
            .ok_or(super::error::I2Error::InvalidSource)?;
        if vector != r.vector.raw() {
            return Err(super::error::I2Error::InvalidDescriptor);
        }
        Ok(super::controller::RoutePlan::Pic { irq, vector })
    }
    fn apply(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        a.require(super::policy::HwOp::PicProgram)?;
        if let super::controller::RoutePlan::Pic { irq, .. } = *p {
            self.0
                .mask_irq(irq)
                .map_err(|_| super::error::I2Error::ControllerFault)
        } else {
            Err(super::error::I2Error::Unsupported)
        }
    }
    fn clear(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        self.apply(p, a)
    }
    fn mask(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        self.apply(p, a)
    }
    fn unmask(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        a.require(super::policy::HwOp::PicProgram)?;
        if let super::controller::RoutePlan::Pic { irq, .. } = *p {
            self.0
                .unmask_irq(irq)
                .map_err(|_| super::error::I2Error::ControllerFault)
        } else {
            Err(super::error::I2Error::Unsupported)
        }
    }
}

impl<P: crate::pic::PortIo> InterruptController for PicBackend<P> {
    fn kind(&self) -> ControllerKind {
        ControllerKind::Pic8259
    }

    fn capabilities(&self) -> ControllerCapabilities {
        ControllerCapabilities::ACKNOWLEDGE
            .union(ControllerCapabilities::MASK)
            .union(ControllerCapabilities::UNMASK)
    }

    fn acknowledge(&mut self, vector: u8) -> core::result::Result<(), ControllerError> {
        if !self.0.is_initialized() {
            return Err(ControllerError::NotInitialized);
        }
        let irq = vector
            .checked_sub(self.0.base())
            .filter(|irq| *irq < IRQ_COUNT)
            .ok_or(ControllerError::InvalidVector)?;
        self.0.eoi_irq(irq);
        Ok(())
    }

    fn mask_irq(&mut self, irq: u8) -> core::result::Result<(), ControllerError> {
        self.0.mask_irq(irq).map_err(|error| match error {
            crate::pic::PicError::InvalidIrq | crate::pic::PicError::CascadeLine => {
                ControllerError::InvalidIrq
            }
            crate::pic::PicError::NotInitialized => ControllerError::NotInitialized,
            _ => ControllerError::HardwareFault,
        })
    }

    fn unmask_irq(&mut self, irq: u8) -> core::result::Result<(), ControllerError> {
        self.0.unmask_irq(irq).map_err(|error| match error {
            crate::pic::PicError::InvalidIrq | crate::pic::PicError::CascadeLine => {
                ControllerError::InvalidIrq
            }
            crate::pic::PicError::NotInitialized => ControllerError::NotInitialized,
            _ => ControllerError::HardwareFault,
        })
    }
}
