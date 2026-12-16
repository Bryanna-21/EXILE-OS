//! I/O APIC routing facts and redirection-entry validation.
use super::error::{I2Error, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoApicInfo {
    pub id: u8,
    pub physical_address: u64,
    pub gsi_base: u32,
    pub redirection_entries: u16,
}
impl IoApicInfo {
    pub fn contains(&self, gsi: u32) -> bool {
        gsi >= self.gsi_base && (gsi - self.gsi_base) < self.redirection_entries as u32
    }
    pub fn validate(&self) -> Result<()> {
        if self.physical_address == 0
            || self.physical_address & 0xfff != 0
            || self.redirection_entries == 0
        {
            Err(I2Error::InvalidDescriptor)
        } else {
            Ok(())
        }
    }
}

/// Adapter over the existing APIC/IOAPIC implementation. Construction and MMIO mapping are
/// owned by the platform layer; I2 only plans and gates operations on the supplied controller.
pub struct IoApicBackend<R: crate::apic::ApicRegs, M: crate::apic::Mmio>(
    pub crate::ioapic::ApicController<R, M>,
);
impl<R: crate::apic::ApicRegs, M: crate::apic::Mmio> super::controller::ControllerBackend
    for IoApicBackend<R, M>
{
    fn kind(&self) -> super::controller::ControllerKind {
        super::controller::ControllerKind::IoApic
    }
    fn capabilities(&self) -> super::controller::Capabilities {
        super::controller::Capabilities::ROUTE
            .union(super::controller::Capabilities::PROGRAM)
            .union(super::controller::Capabilities::AFFINITY)
    }
    fn plan(
        &self,
        r: &super::controller::RouteRequest,
    ) -> super::error::Result<super::controller::RoutePlan> {
        let super::source::InterruptSource::Gsi { gsi } = r.source else {
            return Err(super::error::I2Error::Unsupported);
        };
        if r.destination.apic_id >= 0xff {
            return Err(super::error::I2Error::InvalidCpu);
        }
        let pol = if r.mode.active_low {
            crate::acpi::madt::Polarity::ActiveLow
        } else {
            crate::acpi::madt::Polarity::ActiveHigh
        };
        let trig = if r.mode.level {
            crate::acpi::madt::Trigger::Level
        } else {
            crate::acpi::madt::Trigger::Edge
        };
        let rte = crate::ioapic::Rte::fixed(r.vector.raw(), r.destination.apic_id as u8, pol, trig, true);
        let (lo, hi) = rte.encode();
        Ok(super::controller::RoutePlan::IoApic { gsi, lo, hi })
    }
    fn apply(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        a.require(super::policy::HwOp::IoApicProgram)?;
        if let super::controller::RoutePlan::IoApic { gsi, lo, hi } = *p {
            let rte = crate::ioapic::Rte::decode(lo, hi);
            self.0
                .route_gsi(gsi, rte.vector, rte.dest, rte.polarity, rte.trigger)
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
        a.require(super::policy::HwOp::IoApicProgram)?;
        if let super::controller::RoutePlan::IoApic { gsi, .. } = *p {
            self.0
                .unroute_gsi(gsi)
                .map_err(|_| super::error::I2Error::ControllerFault)
        } else {
            Err(super::error::I2Error::Unsupported)
        }
    }
    fn mask(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        a.require(super::policy::HwOp::IoApicProgram)?;
        if let super::controller::RoutePlan::IoApic { lo, .. } = *p {
            let v = lo as u8;
            crate::irq::InterruptController::mask(&mut self.0, v)
                .map_err(|_| super::error::I2Error::ControllerFault)
        } else {
            Err(super::error::I2Error::Unsupported)
        }
    }
    fn unmask(
        &mut self,
        p: &super::controller::RoutePlan,
        a: &super::policy::HardwareAuthorization,
    ) -> super::error::Result<()> {
        a.require(super::policy::HwOp::IoApicProgram)?;
        if let super::controller::RoutePlan::IoApic { lo, .. } = *p {
            let v = lo as u8;
            crate::irq::InterruptController::unmask(&mut self.0, v)
                .map_err(|_| super::error::I2Error::ControllerFault)
        } else {
            Err(super::error::I2Error::Unsupported)
        }
    }
}
