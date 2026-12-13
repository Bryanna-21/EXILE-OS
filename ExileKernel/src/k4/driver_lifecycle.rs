//! Driver service lifecycle gate. Drivers are not started inside the privileged kernel.
use crate::e2::device_id::DeviceId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverState { Discovered, Admitted, Starting, Running, Quiescing, Stopped, Quarantined }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleError { InvalidTransition, UserServiceRuntimeRequired, ResourceNotRevoked }

pub trait UserServiceEvidence { fn is_isolated_user_service(&self, device: DeviceId) -> bool; }
pub trait ResourceRevocationEvidence { fn all_resources_revoked(&self, device: DeviceId) -> bool; }

pub struct DriverLifecycle { device: DeviceId, state: DriverState }
impl DriverLifecycle {
    pub const fn discovered(device: DeviceId) -> Self { Self { device, state: DriverState::Discovered } }
    pub const fn state(&self) -> DriverState { self.state }
    pub const fn device(&self) -> DeviceId { self.device }
    pub fn admit(&mut self) -> Result<(), LifecycleError> {
        if self.state != DriverState::Discovered { return Err(LifecycleError::InvalidTransition); }
        self.state = DriverState::Admitted; Ok(())
    }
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
