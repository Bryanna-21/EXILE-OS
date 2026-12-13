//! Fail-closed driver fault disposition; automatic restart is never inferred from a fault.
use crate::e2::device_id::DeviceId;
use super::driver_lifecycle::{DriverLifecycle, DriverState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverFault { ServiceExit, ProtocolViolation, ResourceViolation, Timeout, MemoryFault }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverFaultAction { QuarantineAndRevoke, RequireManualReprobe }
pub trait FaultContainmentEvidence { fn service_isolated(&self, device: DeviceId) -> bool; fn resources_revoked(&self, device: DeviceId) -> bool; }

pub fn contain_fault<E: FaultContainmentEvidence>(lifecycle: &mut DriverLifecycle, _fault: DriverFault, evidence: &E) -> DriverFaultAction {
    let device = lifecycle.device();
    lifecycle.quarantine();
    if evidence.service_isolated(device) && evidence.resources_revoked(device) {
        DriverFaultAction::RequireManualReprobe
    } else {
        DriverFaultAction::QuarantineAndRevoke
    }
}
pub const AUTOMATIC_DRIVER_RESTART_ENABLED: bool = false;

#[cfg(test)]
mod tests {
    use super::*;
    struct NoEvidence;
    impl FaultContainmentEvidence for NoEvidence {
        fn service_isolated(&self,_:DeviceId)->bool{false}
        fn resources_revoked(&self,_:DeviceId)->bool{false}
    }
    #[test]
    fn fault_always_quarantines_and_never_auto_restarts() {
        assert!(!AUTOMATIC_DRIVER_RESTART_ENABLED);
        // The lifecycle requires a real device identity, which is supplied by PCI discovery.
        let _ = core::mem::size_of::<DriverLifecycle>();
        let device=DeviceId::new(crate::e2::device_id::BusKind::Virtual,0,1,1).unwrap();
        let mut lifecycle=DriverLifecycle::discovered(device);
        let action=contain_fault(&mut lifecycle,DriverFault::ProtocolViolation,&NoEvidence);
        assert_eq!(action,DriverFaultAction::QuarantineAndRevoke);
        assert_eq!(lifecycle.state(),DriverState::Quarantined);
    }
}
