//! Driver service lifecycle gate. Drivers are not started inside the privileged kernel.
use crate::e2::device_id::DeviceId;
use super::device_admission::DeviceAdmission;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverState { Discovered, Admitted, Starting, Running, Quiescing, Stopped, Quarantined }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleError { InvalidTransition, AdmissionMismatch, UserServiceRuntimeRequired, ResourceNotRevoked }

pub trait UserServiceEvidence { fn is_isolated_user_service(&self, device: DeviceId) -> bool; }
pub trait ResourceRevocationEvidence { fn all_resources_revoked(&self, device: DeviceId) -> bool; }

pub struct DriverLifecycle { device: DeviceId, state: DriverState }
impl DriverLifecycle {
    pub const fn discovered(device: DeviceId) -> Self { Self { device, state: DriverState::Discovered } }
    pub const fn state(&self) -> DriverState { self.state }
    pub const fn device(&self) -> DeviceId { self.device }
    pub fn admit(&mut self, admission: &DeviceAdmission) -> Result<(), LifecycleError> {
        if self.state != DriverState::Discovered { return Err(LifecycleError::InvalidTransition); }
        if admission.device() != self.device { return Err(LifecycleError::AdmissionMismatch); }
        self.state = DriverState::Admitted; Ok(())
    }
    #[cfg(test)]
    fn test_admitted(device: DeviceId) -> Self { Self { device, state: DriverState::Admitted } }
    pub fn begin_start(&mut self) -> Result<(), LifecycleError> {
        if self.state != DriverState::Admitted { return Err(LifecycleError::InvalidTransition); }
        self.state = DriverState::Starting; Ok(())
    }
    pub fn confirm_running<S: UserServiceEvidence>(&mut self, service: &S) -> Result<(), LifecycleError> {
        if self.state != DriverState::Starting { return Err(LifecycleError::InvalidTransition); }
        if !service.is_isolated_user_service(self.device) { return Err(LifecycleError::UserServiceRuntimeRequired); }
        self.state = DriverState::Running; Ok(())
    }
    pub fn quiesce(&mut self) -> Result<(), LifecycleError> {
        if self.state != DriverState::Running { return Err(LifecycleError::InvalidTransition); }
        self.state = DriverState::Quiescing; Ok(())
    }
    pub fn stop<R: ResourceRevocationEvidence>(&mut self, resources: &R) -> Result<(), LifecycleError> {
        if self.state != DriverState::Quiescing && self.state != DriverState::Quarantined { return Err(LifecycleError::InvalidTransition); }
        if !resources.all_resources_revoked(self.device) { return Err(LifecycleError::ResourceNotRevoked); }
        self.state = DriverState::Stopped; Ok(())
    }
    pub fn quarantine(&mut self) { self.state = DriverState::Quarantined; }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2::device_id::{BusKind, DeviceId};
    struct Service(bool);
    impl UserServiceEvidence for Service { fn is_isolated_user_service(&self, _: DeviceId) -> bool { self.0 } }
    struct Resources(bool);
    impl ResourceRevocationEvidence for Resources { fn all_resources_revoked(&self, _: DeviceId) -> bool { self.0 } }
    fn device() -> DeviceId { DeviceId::new(BusKind::Virtual, 0, 1, 1).unwrap() }
    #[test]
    fn lifecycle_requires_isolated_service_and_resource_revocation() {
        let mut d = DriverLifecycle::test_admitted(device());
        d.begin_start().unwrap();
        assert_eq!(d.confirm_running(&Service(false)), Err(LifecycleError::UserServiceRuntimeRequired));
        d.confirm_running(&Service(true)).unwrap();
        assert_eq!(d.state(), DriverState::Running);
        d.quiesce().unwrap();
        assert_eq!(d.stop(&Resources(false)), Err(LifecycleError::ResourceNotRevoked));
        d.stop(&Resources(true)).unwrap();
        assert_eq!(d.state(), DriverState::Stopped);
    }
}
