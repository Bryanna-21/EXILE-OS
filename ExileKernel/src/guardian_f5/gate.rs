use super::error::{Error, Result};
use crate::guardian_b::{
    context::AccessContext, decision::Decision, engine::GuardianEngine, lifecycle::Phase,
};
use crate::guardian_f::{
    admin::AdminPrincipal,
    control::ControlPlane,
    event::{EventKind, SecurityEvent},
    integration::{EnforcementPoint, GateDecision, IntegrationReceipt, SecurityRequest},
    lockdown::RecoveryOperation,
    logging::{LogRecord, SecurityLog},
    monitor::ThreatMonitor,
    status::{SecurityState, Status},
};

/// Policy backend used by every GUARDIAN protected-operation adapter.
pub trait AuthorizationBackend {
    fn is_active(&self) -> bool;
    fn authorize(&mut self, context: &AccessContext) -> Decision;
    fn policy_version(&self) -> u64;
    fn lockdown(&mut self);
}

impl AuthorizationBackend for GuardianEngine {
    fn is_active(&self) -> bool {
        self.state().phase == Phase::Active
    }

    fn authorize(&mut self, context: &AccessContext) -> Decision {
        GuardianEngine::authorize(self, context)
    }

    fn policy_version(&self) -> u64 {
        self.state().generation.0
    }

    fn lockdown(&mut self) {
        GuardianEngine::lockdown(self)
    }
}

/// One bounded mediation point shared by kernel, device, process, service,
/// IPC, and network ingress/egress call sites. It is dormant until both the
/// verified-boot-backed policy engine and the F5 control plane are active.
pub struct IntegrationCoordinator {
    control: ControlPlane,
    monitor: ThreatMonitor,
    log: SecurityLog,
}

impl IntegrationCoordinator {
    pub const fn new() -> Self {
        Self {
            control: ControlPlane::new(),
            monitor: ThreatMonitor::new(),
            log: SecurityLog::new(),
        }
    }

    /// Activation is permitted only after the central policy engine has
    /// completed its own verified-boot-gated activation.
    pub fn activate<B: AuthorizationBackend>(&mut self, backend: &B, tick: u64) -> Result<()> {
        if !backend.is_active() || self.control.status.state != SecurityState::Uninitialized {
            return Err(Error::Inactive);
        }
        self.control.activate(tick).map_err(|_| Error::ControlPlane)
    }

    /// The administrative lockdown transition is applied to the control
    /// plane first; the central policy engine is then irreversibly tightened.
    pub fn emergency_lockdown<B: AuthorizationBackend>(
        &mut self,
        backend: &mut B,
        admin: AdminPrincipal,
        authenticated: bool,
        tick: u64,
    ) -> Result<()> {
        self.control
            .emergency_lockdown(admin, authenticated, tick)
            .map_err(|_| Error::ControlPlane)?;
        backend.lockdown();
        Ok(())
    }

    /// Recovers only the control plane. It never unlocks the B policy engine;
    /// protected operations remain denied until a fresh verified activation.
    pub fn recover(
        &mut self,
        admin: AdminPrincipal,
        authenticated: bool,
        operation: RecoveryOperation,
        tick: u64,
    ) -> Result<()> {
        self.control
            .recover(admin, authenticated, operation, tick)
            .map_err(|_| Error::ControlPlane)
    }

    /// Authorizes one protected operation. Invalid point/domain bindings,
    /// inactive state, policy denials, and evidence exhaustion all fail closed.
    pub fn authorize<B: AuthorizationBackend>(
        &mut self,
        backend: &mut B,
        request: SecurityRequest,
        context: &AccessContext,
        tick: u64,
    ) -> Result<IntegrationReceipt> {
        if !Self::valid_request(request, context) {
            return Err(Error::InvalidRequest);
        }
        if self.control.status.state != SecurityState::Active || !backend.is_active() {
            return Err(Error::Inactive);
        }

        let decision = backend.authorize(context);
        let allowed = matches!(decision, Decision::Allow(_));
        let receipt = IntegrationReceipt {
            request,
            decision: if allowed {
                GateDecision::Allow
            } else {
                GateDecision::Deny
            },
            policy_version: backend.policy_version(),
        };
        let event = SecurityEvent {
            subsystem: request.subsystem,
            kind: if allowed {
                EventKind::Authorized
            } else {
                EventKind::Denied
            },
            severity: if allowed { 0 } else { 2 },
            subject: request.subject,
            object: request.object,
            tick,
        };

        // Evidence is part of the protected decision. If either bounded
        // evidence sink is exhausted, the protected operation is not allowed.
        if self.monitor.record(event).is_err() || self.log.append(event).is_err() {
            return Err(Error::EvidenceCapacity);
        }
        if !allowed {
            return Err(Error::Denied);
        }
        Ok(receipt)
    }

    /// The closure is invoked only after successful authorization and evidence
    /// recording. Callers must place the actual protected operation inside it.
    pub fn mediate<B, T, F>(
        &mut self,
        backend: &mut B,
        request: SecurityRequest,
        context: &AccessContext,
        tick: u64,
        operation: F,
    ) -> Result<(T, IntegrationReceipt)>
    where
        B: AuthorizationBackend,
        F: FnOnce() -> T,
    {
        let receipt = self.authorize(backend, request, context, tick)?;
        Ok((operation(), receipt))
    }

    pub const fn status(&self) -> Status {
        self.control.status
    }

    pub fn pop_log(&mut self) -> Option<LogRecord> {
        self.log.pop()
    }

    pub fn pop_event(&mut self) -> Option<SecurityEvent> {
        self.monitor.pop()
    }

    pub const fn dropped_events(&self) -> u64 {
        self.monitor.dropped()
    }

    fn valid_request(request: SecurityRequest, context: &AccessContext) -> bool {
        if request.subject == 0 || request.operation == 0 {
            return false;
        }
        if request.subject != context.subject.id.get() as u64
            || request.object != context.resource.id.get() as u64
            || request.operation as u32 != context.operation.id.get()
        {
            return false;
        }
        matches!(
            (request.point, request.subsystem),
            (
                EnforcementPoint::KernelOperation,
                crate::guardian_f::event::Subsystem::Kernel
            ) | (
                EnforcementPoint::DeviceAccess,
                crate::guardian_f::event::Subsystem::Device
            ) | (
                EnforcementPoint::ProcessOperation,
                crate::guardian_f::event::Subsystem::Process
            ) | (
                EnforcementPoint::ServiceOperation,
                crate::guardian_f::event::Subsystem::Service
            ) | (
                EnforcementPoint::IpcTransfer,
                crate::guardian_f::event::Subsystem::Ipc
            ) | (
                EnforcementPoint::NetworkIngress,
                crate::guardian_f::event::Subsystem::Network
            ) | (
                EnforcementPoint::NetworkEgress,
                crate::guardian_f::event::Subsystem::Network
            )
        )
    }
}

impl Default for IntegrationCoordinator {
    fn default() -> Self {
        Self::new()
    }
}
