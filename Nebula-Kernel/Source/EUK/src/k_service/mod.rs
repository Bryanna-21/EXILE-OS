//! K-SERVICE: bounded user-process service lifecycle and D5 launch composition.
//!
//! D5 remains the process/address-space owner and D6 remains the capability/IPC owner.
//! This module adds service identity, supervision policy and a D5-backed ELF launch
//! operation; it does not create a second process table or IPC implementation.
#![allow(dead_code)]

#[cfg(not(test))]
mod capability;
mod image_catalog;
mod spawn;

#[cfg(not(test))]
pub use capability::{
    CapabilityError, ServiceCapabilitySet, ServiceCapabilitySpec, grant_service_capabilities,
    grant_service_capability, revoke_service_capabilities, revoke_service_capability,
};
pub use image_catalog::{
    CatalogError, ServiceImage, ServiceImageCatalog, MAX_SERVICE_IMAGE_NAME,
    MAX_SERVICE_IMAGE_SEGMENTS, X86_64_ELF_MACHINE,
};
pub use spawn::{
    LaunchServiceError, RestartLaunchError, ServiceThreadFactory, SpawnError, SpawnedService,
    launch_due_restart, launch_service, spawn_elf_service,
};

use crate::d6::object::Owner;
use crate::d6::service::ServiceName;
use crate::process::{Pid, ProcHandle, ProcState, ProcessTable};

pub const MAX_SERVICE_NAME: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceId {
    slot: u16,
    generation: u32,
}
impl ServiceId {
    pub const fn slot(self) -> usize { self.slot as usize }
    pub const fn generation(self) -> u32 { self.generation }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState { Starting, Running, Stopping, Backoff, Stopped, Failed }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind { Clean, Crash, Fault, Killed }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartPolicy {
    Never,
    OnFailure { max_restarts: u8, initial_backoff: u64, max_backoff: u64 },
    Always { max_restarts: u8, initial_backoff: u64, max_backoff: u64 },
}
impl RestartPolicy {
    fn valid(self) -> bool {
        match self {
            Self::Never => true,
            Self::OnFailure { initial_backoff, max_backoff, .. }
            | Self::Always { initial_backoff, max_backoff, .. } =>
                initial_backoff > 0 && max_backoff >= initial_backoff,
        }
    }
    fn delay(self, attempt: u8) -> Option<u64> {
        let (initial, maximum) = match self {
            Self::Never => return None,
            Self::OnFailure { initial_backoff, max_backoff, .. }
            | Self::Always { initial_backoff, max_backoff, .. } => (initial_backoff, max_backoff),
        };
        if initial == 0 || maximum < initial { return None; }
        let shift = u32::from(attempt.saturating_sub(1)).min(63);
        Some(initial.saturating_mul(1u64.checked_shl(shift).unwrap_or(u64::MAX)).min(maximum))
    }
    fn permits(self, kind: ExitKind, attempt: u8) -> bool {
        match self {
            Self::Never => false,
            Self::OnFailure { max_restarts, .. } => kind != ExitKind::Clean && attempt <= max_restarts,
            Self::Always { max_restarts, .. } => kind != ExitKind::Killed && attempt <= max_restarts,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartRequest {
    pub id: ServiceId,
    pub name: ServiceName,
    pub attempt: u8,
    pub not_before: u64,
    pub previous_pid: Pid,
}

#[derive(Clone, Copy)]
struct Record {
    id: ServiceId, name: ServiceName, process: ProcHandle, pid: Pid, owner: Owner,
    state: ServiceState, policy: RestartPolicy, restarts: u8, restart_at: u64,
    last_exit: Option<ExitKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceReservation { id: ServiceId, name: ServiceName, policy: RestartPolicy }
impl ServiceReservation { pub const fn id(self) -> ServiceId { self.id } }

pub struct ServiceTable<const N: usize> {
    slots: [Option<Record>; N], reservations: [Option<ServiceReservation>; N], generations: [u32; N],
}
impl<const N: usize> Default for ServiceTable<N> { fn default() -> Self { Self::new() } }
impl<const N: usize> ServiceTable<N> {
    pub const fn new() -> Self { Self { slots: [None; N], reservations: [None; N], generations: [0; N] } }
    pub fn live(&self) -> usize { self.slots.iter().flatten().count() }
    pub fn reserved(&self) -> usize { self.reservations.iter().flatten().count() }
    fn get(&self, id: ServiceId) -> Result<&Record, ServiceError> {
        let record = self.slots.get(id.slot()).and_then(Option::as_ref).ok_or(ServiceError::Stale)?;
        if record.id.generation != id.generation { return Err(ServiceError::Stale); }
        Ok(record)
    }
    fn get_mut(&mut self, id: ServiceId) -> Result<&mut Record, ServiceError> {
        let record = self.slots.get_mut(id.slot()).and_then(Option::as_mut).ok_or(ServiceError::Stale)?;
        if record.id.generation != id.generation { return Err(ServiceError::Stale); }
        Ok(record)
    }
    pub fn reserve(&mut self, name: &[u8], policy: RestartPolicy) -> Result<ServiceReservation, ServiceError> {
        if N > u16::MAX as usize { return Err(ServiceError::Full); }
        let name = ServiceName::new(name).map_err(|_| ServiceError::InvalidName)?;
        if !policy.valid() { return Err(ServiceError::InvalidPolicy); }
        if self.slots.iter().flatten().any(|r| r.name == name)
            || self.reservations.iter().flatten().any(|r| r.name == name) { return Err(ServiceError::NameTaken); }
        let slot = (0..N).find(|i| self.slots[*i].is_none() && self.reservations[*i].is_none()).ok_or(ServiceError::Full)?;
        let reservation = ServiceReservation { id: ServiceId { slot: slot as u16, generation: self.generations[slot] }, name, policy };
        self.reservations[slot] = Some(reservation);
        Ok(reservation)
    }
    pub fn cancel_reservation(&mut self, reservation: ServiceReservation) -> Result<(), ServiceError> {
        let slot = reservation.id.slot();
        if self.reservations.get(slot).copied().flatten() != Some(reservation)
            || self.generations.get(slot).copied() != Some(reservation.id.generation) { return Err(ServiceError::Stale); }
        let next = self.generations[slot].checked_add(1).ok_or(ServiceError::GenerationExhausted)?;
        self.reservations[slot] = None; self.generations[slot] = next; Ok(())
    }
    pub fn commit_reservation(&mut self, reservation: ServiceReservation, process: ProcHandle, pid: Pid) -> Result<ServiceId, ServiceError> {
        let slot = reservation.id.slot();
        if self.reservations.get(slot).copied().flatten() != Some(reservation)
            || self.generations.get(slot).copied() != Some(reservation.id.generation) { return Err(ServiceError::Stale); }
        if self.slots.iter().flatten().any(|r| r.process == process || r.pid == pid) { return Err(ServiceError::ProcessTaken); }
        let owner = Owner::from_pid(pid).map_err(|_| ServiceError::InvalidOwner)?;
        self.reservations[slot] = None;
        self.slots[slot] = Some(Record { id: reservation.id, name: reservation.name, process, pid, owner,
            state: ServiceState::Starting, policy: reservation.policy, restarts: 0, restart_at: 0, last_exit: None });
        Ok(reservation.id)
    }
    pub fn register(&mut self, name: &[u8], process: ProcHandle, pid: Pid, policy: RestartPolicy) -> Result<ServiceId, ServiceError> {
        if self.slots.iter().flatten().any(|r| r.process == process || r.pid == pid) { return Err(ServiceError::ProcessTaken); }
        let reservation = self.reserve(name, policy)?;
        match self.commit_reservation(reservation, process, pid) {
            Ok(id) => Ok(id), Err(error) => { let _ = self.cancel_reservation(reservation); Err(error) }
        }
    }
    pub fn mark_running(&mut self, id: ServiceId, pid: Pid) -> Result<(), ServiceError> {
        let r = self.get_mut(id)?; if r.pid != pid || r.state != ServiceState::Starting { return Err(ServiceError::BadTransition); }
        r.state = ServiceState::Running; Ok(())
    }
    pub fn mark_start_failed(&mut self, id: ServiceId, pid: Pid) -> Result<(), ServiceError> {
        let r = self.get_mut(id)?; if r.pid != pid || r.state != ServiceState::Starting { return Err(ServiceError::BadTransition); }
        r.state = ServiceState::Stopping; Ok(())
    }
    pub fn state(&self, id: ServiceId) -> Result<ServiceState, ServiceError> { Ok(self.get(id)?.state) }
    pub fn pid(&self, id: ServiceId) -> Result<Pid, ServiceError> { Ok(self.get(id)?.pid) }
    pub fn owner(&self, id: ServiceId) -> Result<Owner, ServiceError> { Ok(self.get(id)?.owner) }
    pub fn service_for_process(&self, pid: Pid) -> Option<ServiceId> { self.slots.iter().flatten().find(|r| r.pid == pid).map(|r| r.id) }
    pub fn begin_stop(&mut self, id: ServiceId) -> Result<(), ServiceError> {
        let r = self.get_mut(id)?;
        match r.state { ServiceState::Running | ServiceState::Starting => r.state = ServiceState::Stopping,
            ServiceState::Backoff | ServiceState::Failed => r.state = ServiceState::Stopped,
            ServiceState::Stopping => return Ok(()), ServiceState::Stopped => return Err(ServiceError::BadTransition) }
        Ok(())
    }
    pub fn process_reaped<const P: usize>(&mut self, id: ServiceId, processes: &ProcessTable<P>, kind: ExitKind, now: u64) -> Result<Option<RestartRequest>, ServiceError> {
        let r = self.get_mut(id)?;
        if processes.state(r.process).map_err(|_| ServiceError::Stale)? != ProcState::Zombie { return Err(ServiceError::ProcessNotReaped); }
        if !matches!(r.state, ServiceState::Running | ServiceState::Stopping) { return Err(ServiceError::BadTransition); }
        r.last_exit = Some(kind);
        let Some(next_attempt) = r.restarts.checked_add(1) else { r.state = ServiceState::Failed; return Ok(None); };
        if !r.policy.permits(kind, next_attempt) { r.state = match kind { ExitKind::Clean | ExitKind::Killed => ServiceState::Stopped, _ => ServiceState::Failed }; return Ok(None); }
        let deadline = now.saturating_add(r.policy.delay(next_attempt).ok_or(ServiceError::InvalidPolicy)?);
        r.restarts = next_attempt; r.restart_at = deadline; r.state = ServiceState::Backoff;
        Ok(Some(RestartRequest { id, name: r.name, attempt: next_attempt, not_before: deadline, previous_pid: r.pid }))
    }
    pub fn due_restart(&self, now: u64) -> Option<RestartRequest> {
        self.slots.iter().flatten().find(|r| r.state == ServiceState::Backoff && now >= r.restart_at)
            .map(|r| RestartRequest { id: r.id, name: r.name, attempt: r.restarts, not_before: r.restart_at, previous_pid: r.pid })
    }
    pub fn bind_restart(&mut self, request: RestartRequest, process: ProcHandle, pid: Pid) -> Result<(), ServiceError> {
        let owner = Owner::from_pid(pid).map_err(|_| ServiceError::InvalidOwner)?;
        { let r = self.get(request.id)?;
            if r.state != ServiceState::Backoff || r.restarts != request.attempt || r.name != request.name
                || r.pid != request.previous_pid || r.restart_at != request.not_before { return Err(ServiceError::BadTransition); }
            if r.pid == pid || r.process == process { return Err(ServiceError::Stale); } }
        if self.slots.iter().flatten().any(|other| other.id != request.id && (other.process == process || other.pid == pid)) { return Err(ServiceError::ProcessTaken); }
        let r = self.get_mut(request.id)?; r.process = process; r.pid = pid; r.owner = owner; r.state = ServiceState::Starting; r.restart_at = 0; Ok(())
    }
    pub fn unregister(&mut self, id: ServiceId) -> Result<(), ServiceError> {
        let r = self.get(id)?;
        if matches!(r.state, ServiceState::Running | ServiceState::Starting | ServiceState::Stopping) { return Err(ServiceError::Busy); }
        let slot = id.slot(); let next = self.generations[slot].checked_add(1).ok_or(ServiceError::GenerationExhausted)?;
        self.slots[slot] = None; self.generations[slot] = next; Ok(())
    }
    pub fn check_invariants(&self) -> Result<(), ServiceError> {
        for (i, reservation) in self.reservations.iter().enumerate() { if let Some(reservation) = reservation {
            if reservation.id.slot() != i || reservation.id.generation != self.generations[i] || self.slots[i].is_some()
                || self.reservations.iter().flatten().filter(|other| other.name == reservation.name).count()
                    + self.slots.iter().flatten().filter(|other| other.name == reservation.name).count() != 1 { return Err(ServiceError::Corrupt); }
        }}
        for (i, r) in self.slots.iter().enumerate() { let Some(r) = r else { continue };
            if r.id.slot() != i || r.id.generation != self.generations[i] { return Err(ServiceError::Corrupt); }
            if self.slots.iter().flatten().filter(|other| other.name == r.name).count() != 1 { return Err(ServiceError::DuplicateName); }
            if r.owner != Owner::from_pid(r.pid).map_err(|_| ServiceError::InvalidOwner)? { return Err(ServiceError::Corrupt); }
            if r.state == ServiceState::Backoff && r.restart_at == 0 { return Err(ServiceError::Corrupt); }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceError { InvalidName, InvalidOwner, NameTaken, ProcessTaken, Full, Stale, BadTransition,
    ProcessNotReaped, InvalidPolicy, Busy, GenerationExhausted, DuplicateName, Corrupt }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reservation_precedes_spawn_and_prevents_name_or_slot_races() {
        let mut services = ServiceTable::<2>::new(); let reservation = services.reserve(b"storage", RestartPolicy::Never).unwrap();
        assert_eq!(services.reserved(), 1); assert_eq!(services.live(), 0);
        assert_eq!(services.reserve(b"storage", RestartPolicy::Never), Err(ServiceError::NameTaken));
        assert_eq!(services.commit_reservation(reservation, ProcHandle(1), Pid(10)), Ok(reservation.id()));
        assert_eq!(services.reserved(), 0); assert_eq!(services.state(reservation.id()), Ok(ServiceState::Starting));
        assert_eq!(services.check_invariants(), Ok(()));
    }
    #[test]
    fn cancelled_reservation_invalidates_copied_identity() {
        let mut services = ServiceTable::<1>::new(); let reservation = services.reserve(b"network", RestartPolicy::Never).unwrap();
        services.cancel_reservation(reservation).unwrap();
        assert_eq!(services.commit_reservation(reservation, ProcHandle(1), Pid(10)), Err(ServiceError::Stale));
        let next = services.reserve(b"network", RestartPolicy::Never).unwrap();
        assert_ne!(next.id().generation(), reservation.id().generation()); assert_eq!(services.check_invariants(), Ok(()));
    }
    #[test]
    fn restart_uses_bounded_exponential_backoff_and_new_process_identity() {
        let mut services = ServiceTable::<2>::new();
        let policy = RestartPolicy::OnFailure { max_restarts: 2, initial_backoff: 5, max_backoff: 8 };
        let id = services.register(b"echo", ProcHandle(1), Pid(10), policy).unwrap(); services.mark_running(id, Pid(10)).unwrap();
        let mut processes = ProcessTable::<4>::new(); processes.set_state(ProcHandle(1), ProcState::Zombie);
        let first = services.process_reaped(id, &processes, ExitKind::Crash, 100).unwrap().unwrap();
        assert_eq!(first.attempt, 1); assert_eq!(first.not_before, 105); assert_eq!(services.state(id), Ok(ServiceState::Backoff));
        assert!(services.due_restart(104).is_none()); assert_eq!(services.due_restart(105), Some(first));
        services.bind_restart(first, ProcHandle(2), Pid(11)).unwrap(); services.mark_running(id, Pid(11)).unwrap();
        processes.set_state(ProcHandle(2), ProcState::Zombie);
        let second = services.process_reaped(id, &processes, ExitKind::Fault, 200).unwrap().unwrap();
        assert_eq!(second.attempt, 2); assert_eq!(second.not_before, 208);
        services.bind_restart(second, ProcHandle(3), Pid(12)).unwrap(); services.mark_running(id, Pid(12)).unwrap();
        assert_eq!(services.check_invariants(), Ok(()));
    }
    struct FakeEnv;
    impl crate::process::ProcessEnv for FakeEnv {}
    struct FakeThreads;
    impl ServiceThreadFactory for FakeThreads {
        type Error = ();
        fn create_service_thread(&mut self, _: ServiceId, _: ProcHandle) -> Result<crate::thread::Handle, Self::Error> { Ok(crate::thread::Handle(7)) }
        fn discard_unowned_thread(&mut self, _: crate::thread::Handle) {}
    }
    #[test]
    fn generic_named_service_launch_commits_identity_after_d5_spawn() {
        let mut services = ServiceTable::<2>::new(); let mut processes = ProcessTable::<4>::new();
        let mut env = FakeEnv; let mut threads = FakeThreads;
        let launched = launch_service(&mut services, &mut processes, &mut env, &mut threads, b"storage",
            RestartPolicy::Never, None, crate::process::Limits, 0x1000, b"\x7fELF", 0).unwrap();
        assert_eq!(launched.service.slot(), 0); assert_eq!(services.live(), 1);
        assert_eq!(services.state(launched.service), Ok(ServiceState::Running)); assert_eq!(processes.spawn_calls, 1);
        assert_eq!(services.check_invariants(), Ok(()));
    }
}
