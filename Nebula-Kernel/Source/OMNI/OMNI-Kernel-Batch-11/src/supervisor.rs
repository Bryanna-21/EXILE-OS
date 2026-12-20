//! Bounded, allocation-free service supervision policy for the native OMNI init runtime.
//!
//! This module owns policy and lifecycle state only. It does not spawn processes or claim that
//! a hosted state-machine test is proof of ring-3 supervision; the boot runtime must execute the
//! returned start/stop actions through its process and scheduler interfaces.
use crate::service::{MAX_SERVICE_NAME, MAX_SERVICES};

pub const MAX_DEPENDENCIES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidName,
    Duplicate,
    Capacity,
    TooManyDependencies,
    MissingDependency,
    DependencyCycle,
    UnknownService,
    InvalidState,
    StaleProcess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartPolicy {
    Never,
    OnFailure {
        max_restarts: u8,
        initial_backoff: u64,
        max_backoff: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Pending,
    Starting,
    Running,
    Healthy,
    Stopping,
    Backoff,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceName {
    bytes: [u8; MAX_SERVICE_NAME],
    len: u8,
}

impl ServiceName {
    pub fn parse(input: &[u8]) -> Result<Self, Error> {
        if input.is_empty() || input.len() > MAX_SERVICE_NAME {
            return Err(Error::InvalidName);
        }
        let mut bytes = [0; MAX_SERVICE_NAME];
        for (index, byte) in input.iter().copied().enumerate() {
            if !byte.is_ascii_lowercase()
                && !byte.is_ascii_digit()
                && !matches!(byte, b'.' | b'_' | b'-')
            {
                return Err(Error::InvalidName);
            }
            bytes[index] = byte;
        }
        Ok(Self {
            bytes,
            len: input.len() as u8,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ServiceManifest<'a> {
    pub name: &'a [u8],
    pub dependencies: &'a [&'a [u8]],
    pub restart: RestartPolicy,
    pub health_timeout_ticks: u64,
    pub shutdown_timeout_ticks: u64,
}

#[derive(Clone, Copy)]
struct Entry {
    name: ServiceName,
    dependencies: [Option<ServiceName>; MAX_DEPENDENCIES],
    dependency_count: u8,
    restart: RestartPolicy,
    health_timeout: u64,
    shutdown_timeout: u64,
    state: ServiceState,
    pid: u32,
    started_at: u64,
    last_heartbeat: u64,
    stop_deadline: u64,
    stop_acknowledged: bool,
    restart_count: u8,
    restart_at: u64,
}

const EMPTY_ENTRY: Option<Entry> = None;

/// Fixed-capacity supervisor. All times are monotonic scheduler ticks.
pub struct Supervisor {
    entries: [Option<Entry>; MAX_SERVICES],
    shutting_down: bool,
}

impl Supervisor {
    pub const fn new() -> Self {
        Self {
            entries: [EMPTY_ENTRY; MAX_SERVICES],
            shutting_down: false,
        }
    }

    fn index(&self, name: ServiceName) -> Result<usize, Error> {
        self.entries
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.name == name))
            .ok_or(Error::UnknownService)
    }

    /// Install one manifest. Dependencies may be declared before or after their providers.
    pub fn add(&mut self, manifest: ServiceManifest<'_>) -> Result<(), Error> {
        let name = ServiceName::parse(manifest.name)?;
        if self
            .entries
            .iter()
            .flatten()
            .any(|entry| entry.name == name)
        {
            return Err(Error::Duplicate);
        }
        if manifest.dependencies.len() > MAX_DEPENDENCIES {
            return Err(Error::TooManyDependencies);
        }
        if manifest.health_timeout_ticks == 0 || manifest.shutdown_timeout_ticks == 0 {
            return Err(Error::InvalidState);
        }
        if let RestartPolicy::OnFailure {
            initial_backoff,
            max_backoff,
            ..
        } = manifest.restart
            && (initial_backoff == 0 || max_backoff < initial_backoff)
        {
            return Err(Error::InvalidState);
        }
        let mut dependencies = [None; MAX_DEPENDENCIES];
        for (index, dependency) in manifest.dependencies.iter().enumerate() {
            let dependency = ServiceName::parse(dependency)?;
            if dependency == name || dependencies[..index].contains(&Some(dependency)) {
                return Err(Error::DependencyCycle);
            }
            dependencies[index] = Some(dependency);
        }
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Capacity)?;
        self.entries[slot] = Some(Entry {
            name,
            dependencies,
            dependency_count: manifest.dependencies.len() as u8,
            restart: manifest.restart,
            health_timeout: manifest.health_timeout_ticks,
            shutdown_timeout: manifest.shutdown_timeout_ticks,
            state: ServiceState::Pending,
            pid: 0,
            started_at: 0,
            last_heartbeat: 0,
            stop_deadline: 0,
            stop_acknowledged: false,
            restart_count: 0,
            restart_at: 0,
        });
        Ok(())
    }

    /// Validate all references and return a stable topological start order.
    pub fn start_order(&self) -> Result<[Option<ServiceName>; MAX_SERVICES], Error> {
        let mut order = [None; MAX_SERVICES];
        let mut emitted = [false; MAX_SERVICES];
        for entry in self.entries.iter().flatten() {
            for dependency in entry
                .dependencies
                .iter()
                .take(entry.dependency_count as usize)
                .flatten()
            {
                if !self.entries.iter().any(|candidate| {
                    candidate.is_some_and(|candidate| candidate.name == *dependency)
                }) {
                    return Err(Error::MissingDependency);
                }
            }
        }
        let mut count = 0;
        while count < self.entries.iter().flatten().count() {
            let mut progress = false;
            for (index, candidate) in self.entries.iter().enumerate() {
                let Some(candidate) = candidate else { continue };
                if emitted[index] {
                    continue;
                }
                let ready = candidate
                    .dependencies
                    .iter()
                    .take(candidate.dependency_count as usize)
                    .flatten()
                    .all(|dependency| {
                        self.entries.iter().enumerate().any(|(dep_index, entry)| {
                            emitted[dep_index]
                                && entry.is_some_and(|entry| entry.name == *dependency)
                        })
                    });
                if ready {
                    order[count] = Some(candidate.name);
                    emitted[index] = true;
                    count += 1;
                    progress = true;
                    break;
                }
            }
            if !progress {
                return Err(Error::DependencyCycle);
            }
        }
        Ok(order)
    }

    fn dependencies_running(&self, entry: &Entry) -> bool {
        entry
            .dependencies
            .iter()
            .take(entry.dependency_count as usize)
            .flatten()
            .all(|dependency| {
                self.entries.iter().flatten().any(|candidate| {
                    candidate.name == *dependency
                        && matches!(
                            candidate.state,
                            ServiceState::Running | ServiceState::Healthy
                        )
                })
            })
    }

    /// Return the next dependency-ready service whose restart deadline has elapsed.
    pub fn next_startable(&self, now: u64) -> Option<ServiceName> {
        if self.shutting_down {
            return None;
        }
        self.entries
            .iter()
            .flatten()
            .find(|entry| {
                (matches!(entry.state, ServiceState::Pending)
                    || (entry.state == ServiceState::Backoff && now >= entry.restart_at))
                    && self.dependencies_running(entry)
            })
            .map(|entry| entry.name)
    }

    pub fn mark_started(&mut self, name: &[u8], pid: u32, now: u64) -> Result<(), Error> {
        let name = ServiceName::parse(name)?;
        let index = self.index(name)?;
        let entry = self.entries[index].as_mut().ok_or(Error::UnknownService)?;
        if !matches!(entry.state, ServiceState::Pending | ServiceState::Backoff) || pid == 0 {
            return Err(Error::InvalidState);
        }
        entry.state = ServiceState::Running;
        entry.pid = pid;
        entry.started_at = now;
        entry.last_heartbeat = now;
        entry.stop_acknowledged = false;
        entry.stop_deadline = 0;
        Ok(())
    }

    pub fn heartbeat(&mut self, name: &[u8], pid: u32, now: u64) -> Result<(), Error> {
        let name = ServiceName::parse(name)?;
        let index = self.index(name)?;
        let entry = self.entries[index].as_mut().ok_or(Error::UnknownService)?;
        if entry.pid != pid || !matches!(entry.state, ServiceState::Running | ServiceState::Healthy)
        {
            return Err(Error::StaleProcess);
        }
        entry.last_heartbeat = now;
        entry.state = ServiceState::Healthy;
        Ok(())
    }

    /// Return the first service whose startup or heartbeat health deadline has expired.
    pub fn health_timeout(&self, now: u64) -> Option<(ServiceName, u32)> {
        self.entries.iter().flatten().find_map(|entry| {
            let since = if entry.state == ServiceState::Starting {
                entry.started_at
            } else {
                entry.last_heartbeat
            };
            (matches!(
                entry.state,
                ServiceState::Running | ServiceState::Healthy | ServiceState::Starting
            ) && now.saturating_sub(since) >= entry.health_timeout)
                .then_some((entry.name, entry.pid))
        })
    }

    /// Record process exit. Failed services receive bounded exponential restart backoff.
    pub fn process_exited(
        &mut self,
        name: &[u8],
        pid: u32,
        clean: bool,
        now: u64,
    ) -> Result<ServiceState, Error> {
        let name = ServiceName::parse(name)?;
        let index = self.index(name)?;
        let entry = self.entries[index].as_mut().ok_or(Error::UnknownService)?;
        if entry.pid != pid || pid == 0 {
            return Err(Error::StaleProcess);
        }
        entry.pid = 0;
        entry.stop_acknowledged = false;
        entry.stop_deadline = 0;
        if clean || self.shutting_down {
            entry.state = ServiceState::Stopped;
            return Ok(entry.state);
        }
        match entry.restart {
            RestartPolicy::Never => entry.state = ServiceState::Failed,
            RestartPolicy::OnFailure {
                max_restarts,
                initial_backoff,
                max_backoff,
            } => {
                if entry.restart_count >= max_restarts {
                    entry.state = ServiceState::Failed;
                } else {
                    let shift = u32::from(entry.restart_count.min(63));
                    let delay = initial_backoff
                        .checked_shl(shift)
                        .unwrap_or(u64::MAX)
                        .min(max_backoff);
                    entry.restart_count = entry.restart_count.saturating_add(1);
                    entry.restart_at = now.saturating_add(delay);
                    entry.state = ServiceState::Backoff;
                }
            }
        }
        Ok(entry.state)
    }

    /// Fail services that can no longer start because a required dependency has
    /// entered a terminal state. Repeats until stable so failure propagates through
    /// arbitrarily deep dependency chains in one bounded pass.
    ///
    /// Running dependents are deliberately not killed here: the runtime must first
    /// request their orderly shutdown and reap their processes through canonical APIs.
    pub fn reconcile_dependency_failures(&mut self) -> usize {
        if self.shutting_down {
            return 0;
        }
        let mut failed = 0;
        loop {
            let mut changed = false;
            for index in 0..self.entries.len() {
                let Some(entry) = self.entries[index] else {
                    continue;
                };
                if !matches!(entry.state, ServiceState::Pending | ServiceState::Backoff) {
                    continue;
                }
                let dependency_failed = entry
                    .dependencies
                    .iter()
                    .take(entry.dependency_count as usize)
                    .flatten()
                    .any(|dependency| {
                        self.entries.iter().flatten().any(|candidate| {
                            candidate.name == *dependency
                                && matches!(
                                    candidate.state,
                                    ServiceState::Failed | ServiceState::Stopped
                                )
                        })
                    });
                if dependency_failed && let Some(current) = self.entries[index].as_mut() {
                    current.state = ServiceState::Failed;
                    current.pid = 0;
                    failed += 1;
                    changed = true;
                }
            }
            if !changed {
                return failed;
            }
        }
    }

    pub fn state(&self, name: &[u8]) -> Result<ServiceState, Error> {
        let name = ServiceName::parse(name)?;
        Ok(self.entries[self.index(name)?]
            .ok_or(Error::UnknownService)?
            .state)
    }

    /// Begin orderly shutdown of running services whose dependency chain contains a
    /// terminally failed or stopped service. Select leaves first so dependents stop before
    /// the providers they rely on. Repeated calls advance the reverse dependency order.
    pub fn next_dependency_stop(&mut self, now: u64) -> Option<(ServiceName, u32, u64)> {
        if self.shutting_down {
            return None;
        }
        let mut affected = [false; MAX_SERVICES];
        for (index, entry) in self.entries.iter().enumerate() {
            affected[index] = entry.is_some_and(|entry| {
                matches!(entry.state, ServiceState::Failed | ServiceState::Stopped)
            });
        }
        // The graph is bounded by MAX_SERVICES. A monotonic fixed-point pass marks every
        // transitive dependent without allocation or recursion.
        loop {
            let mut changed = false;
            for (index, entry) in self.entries.iter().enumerate() {
                let Some(entry) = entry else { continue };
                if affected[index] {
                    continue;
                }
                let depends_on_affected = entry
                    .dependencies
                    .iter()
                    .take(entry.dependency_count as usize)
                    .flatten()
                    .any(|dependency| {
                        self.entries
                            .iter()
                            .enumerate()
                            .any(|(dep_index, candidate)| {
                                affected[dep_index]
                                    && candidate
                                        .is_some_and(|candidate| candidate.name == *dependency)
                            })
                    });
                if depends_on_affected {
                    affected[index] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // Do not issue another stop request while an affected service is already
        // shutting down. The runtime must acknowledge/reap it (or handle its deadline)
        // before the next dependent in the reverse-order sequence can be selected.
        if self.entries.iter().enumerate().any(|(index, entry)| {
            affected[index] && entry.is_some_and(|entry| entry.state == ServiceState::Stopping)
        }) {
            return None;
        }
        let selected = self.entries.iter().enumerate().find_map(|(index, entry)| {
            let entry = entry.as_ref()?;
            if !affected[index]
                || !matches!(entry.state, ServiceState::Running | ServiceState::Healthy)
            {
                return None;
            }
            let has_affected_running_dependent =
                self.entries.iter().enumerate().any(|(other_index, other)| {
                    affected[other_index]
                        && other.is_some_and(|other| {
                            matches!(other.state, ServiceState::Running | ServiceState::Healthy)
                                && other
                                    .dependencies
                                    .iter()
                                    .take(other.dependency_count as usize)
                                    .flatten()
                                    .any(|dependency| *dependency == entry.name)
                        })
                });
            (!has_affected_running_dependent).then_some(index)
        })?;
        let entry = self.entries[selected].as_mut()?;
        entry.state = ServiceState::Stopping;
        entry.stop_acknowledged = false;
        entry.stop_deadline = now.saturating_add(entry.shutdown_timeout);
        Some((entry.name, entry.pid, entry.stop_deadline))
    }

    /// Stop pending/backoff services and prevent further launches or restart attempts.
    pub fn begin_shutdown(&mut self) {
        self.shutting_down = true;
        for entry in self.entries.iter_mut().flatten() {
            if matches!(entry.state, ServiceState::Pending | ServiceState::Backoff) {
                entry.state = ServiceState::Stopped;
            }
        }
    }

    /// Begin reverse-dependency shutdown. The caller sends the returned stop request over IPC.
    pub fn next_stop(&mut self, now: u64) -> Option<(ServiceName, u32, u64)> {
        self.begin_shutdown();
        if self
            .entries
            .iter()
            .flatten()
            .any(|entry| entry.state == ServiceState::Stopping)
        {
            return None;
        }
        let selected = self.entries.iter().enumerate().find_map(|(index, entry)| {
            let entry = entry.as_ref()?;
            if !matches!(entry.state, ServiceState::Running | ServiceState::Healthy) {
                return None;
            }
            let has_running_dependent = self.entries.iter().flatten().any(|other| {
                matches!(other.state, ServiceState::Running | ServiceState::Healthy)
                    && other
                        .dependencies
                        .iter()
                        .take(other.dependency_count as usize)
                        .flatten()
                        .any(|dependency| *dependency == entry.name)
            });
            (!has_running_dependent).then_some(index)
        })?;
        let entry = self.entries[selected].as_mut()?;
        entry.state = ServiceState::Stopping;
        entry.stop_deadline = now.saturating_add(entry.shutdown_timeout);
        Some((entry.name, entry.pid, entry.stop_deadline))
    }

    pub fn stop_acknowledged(&mut self, name: &[u8], pid: u32) -> Result<(), Error> {
        let name = ServiceName::parse(name)?;
        let index = self.index(name)?;
        let entry = self.entries[index].as_mut().ok_or(Error::UnknownService)?;
        if entry.pid != pid || pid == 0 || entry.state != ServiceState::Stopping {
            return Err(Error::StaleProcess);
        }
        if entry.stop_acknowledged {
            return Err(Error::InvalidState);
        }
        // Acknowledgement records that service cleanup completed. The process remains
        // owned and must still exit and be canonically reaped before the policy advances.
        entry.stop_acknowledged = true;
        Ok(())
    }

    pub fn stop_acknowledged_for(&self, name: &[u8], pid: u32) -> Result<bool, Error> {
        let name = ServiceName::parse(name)?;
        let entry = self.entries[self.index(name)?].ok_or(Error::UnknownService)?;
        if entry.pid != pid || pid == 0 || entry.state != ServiceState::Stopping {
            return Err(Error::StaleProcess);
        }
        Ok(entry.stop_acknowledged)
    }

    pub fn stop_requested(&self, name: &[u8], pid: u32) -> Result<bool, Error> {
        let name = ServiceName::parse(name)?;
        let entry = self.entries[self.index(name)?].ok_or(Error::UnknownService)?;
        if entry.pid != pid || pid == 0 {
            return Err(Error::StaleProcess);
        }
        Ok(entry.state == ServiceState::Stopping)
    }

    /// Record that the runtime force-terminated and canonically reaped a service
    /// whose graceful-stop deadline expired. The PID must still match the outstanding
    /// stop transaction; stale completions cannot advance dependency shutdown.
    pub fn stop_force_reaped(&mut self, name: &[u8], pid: u32) -> Result<(), Error> {
        let name = ServiceName::parse(name)?;
        let index = self.index(name)?;
        let entry = self.entries[index].as_mut().ok_or(Error::UnknownService)?;
        if entry.pid != pid || pid == 0 || entry.state != ServiceState::Stopping {
            return Err(Error::StaleProcess);
        }
        entry.pid = 0;
        entry.stop_acknowledged = false;
        entry.stop_deadline = 0;
        entry.state = ServiceState::Stopped;
        Ok(())
    }

    /// Return a process that exceeded its graceful-shutdown deadline and must be force-stopped.
    pub fn shutdown_timeout(&self, now: u64) -> Option<(ServiceName, u32)> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.state == ServiceState::Stopping && now >= entry.stop_deadline)
            .map(|entry| (entry.name, entry.pid))
    }

    pub fn shutdown_complete(&self) -> bool {
        self.entries.iter().flatten().all(|entry| {
            matches!(
                entry.state,
                ServiceState::Pending | ServiceState::Stopped | ServiceState::Failed
            )
        })
    }
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEVER: RestartPolicy = RestartPolicy::Never;
    const fn manifest<'a>(name: &'a [u8], dependencies: &'a [&'a [u8]]) -> ServiceManifest<'a> {
        ServiceManifest {
            name,
            dependencies,
            restart: NEVER,
            health_timeout_ticks: 10,
            shutdown_timeout_ticks: 5,
        }
    }

    #[test]
    fn manifests_validate_and_start_in_dependency_order() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"app", &[b"network"])).unwrap();
        supervisor.add(manifest(b"network", &[])).unwrap();
        let order = supervisor.start_order().unwrap();
        assert_eq!(order[0].unwrap().as_bytes(), b"network");
        assert_eq!(order[1].unwrap().as_bytes(), b"app");
        assert_eq!(supervisor.next_startable(0).unwrap().as_bytes(), b"network");
        supervisor.mark_started(b"network", 10, 1).unwrap();
        assert_eq!(supervisor.next_startable(1).unwrap().as_bytes(), b"app");
    }

    #[test]
    fn missing_and_cyclic_dependencies_fail_closed() {
        let mut missing = Supervisor::new();
        missing.add(manifest(b"app", &[b"network"])).unwrap();
        assert_eq!(missing.start_order(), Err(Error::MissingDependency));
        let mut cycle = Supervisor::new();
        cycle.add(manifest(b"app", &[b"network"])).unwrap();
        cycle.add(manifest(b"network", &[b"app"])).unwrap();
        assert_eq!(cycle.start_order(), Err(Error::DependencyCycle));
    }

    #[test]
    fn heartbeat_and_stale_pid_are_checked() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"svc", &[])).unwrap();
        supervisor.mark_started(b"svc", 7, 1).unwrap();
        assert_eq!(supervisor.health_timeout(11).unwrap().1, 7);
        supervisor.heartbeat(b"svc", 7, 9).unwrap();
        assert_eq!(supervisor.health_timeout(18), None);
        assert_eq!(
            supervisor.heartbeat(b"svc", 8, 10),
            Err(Error::StaleProcess)
        );
    }

    #[test]
    fn restart_backoff_is_bounded_and_exhausts_budget() {
        let mut supervisor = Supervisor::new();
        supervisor
            .add(ServiceManifest {
                name: b"svc",
                dependencies: &[],
                restart: RestartPolicy::OnFailure {
                    max_restarts: 2,
                    initial_backoff: 3,
                    max_backoff: 5,
                },
                health_timeout_ticks: 10,
                shutdown_timeout_ticks: 5,
            })
            .unwrap();
        supervisor.mark_started(b"svc", 1, 0).unwrap();
        assert_eq!(
            supervisor.process_exited(b"svc", 1, false, 10),
            Ok(ServiceState::Backoff)
        );
        assert_eq!(supervisor.next_startable(12), None);
        assert_eq!(supervisor.next_startable(13).unwrap().as_bytes(), b"svc");
        supervisor.mark_started(b"svc", 2, 13).unwrap();
        assert_eq!(
            supervisor.process_exited(b"svc", 2, false, 20),
            Ok(ServiceState::Backoff)
        );
        supervisor.mark_started(b"svc", 3, 25).unwrap();
        assert_eq!(
            supervisor.process_exited(b"svc", 3, false, 30),
            Ok(ServiceState::Failed)
        );
    }

    #[test]
    fn terminal_dependency_failure_propagates_through_pending_chain() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"app", &[b"middleware"])).unwrap();
        supervisor
            .add(manifest(b"middleware", &[b"network"]))
            .unwrap();
        supervisor.add(manifest(b"network", &[])).unwrap();
        supervisor.mark_started(b"network", 7, 0).unwrap();
        assert_eq!(
            supervisor.process_exited(b"network", 7, false, 1),
            Ok(ServiceState::Failed)
        );

        assert_eq!(supervisor.reconcile_dependency_failures(), 2);
        assert_eq!(supervisor.state(b"middleware"), Ok(ServiceState::Failed));
        assert_eq!(supervisor.state(b"app"), Ok(ServiceState::Failed));
        assert_eq!(supervisor.next_startable(100), None);
        assert_eq!(supervisor.reconcile_dependency_failures(), 0);
    }

    #[test]
    fn dependency_failure_reconciliation_does_not_kill_running_dependents() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"network", &[])).unwrap();
        supervisor.add(manifest(b"app", &[b"network"])).unwrap();
        supervisor.mark_started(b"network", 1, 0).unwrap();
        supervisor.mark_started(b"app", 2, 0).unwrap();
        assert_eq!(
            supervisor.process_exited(b"network", 1, false, 1),
            Ok(ServiceState::Failed)
        );

        assert_eq!(supervisor.reconcile_dependency_failures(), 0);
        assert_eq!(supervisor.state(b"app"), Ok(ServiceState::Running));
    }

    #[test]
    fn failed_dependency_stops_running_dependents_in_reverse_order() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"network", &[])).unwrap();
        supervisor
            .add(manifest(b"middleware", &[b"network"]))
            .unwrap();
        supervisor.add(manifest(b"app", &[b"middleware"])).unwrap();
        supervisor.mark_started(b"network", 1, 0).unwrap();
        supervisor.mark_started(b"middleware", 2, 0).unwrap();
        supervisor.mark_started(b"app", 3, 0).unwrap();
        assert_eq!(
            supervisor.process_exited(b"network", 1, false, 1),
            Ok(ServiceState::Failed)
        );

        let (name, pid, deadline) = supervisor.next_dependency_stop(2).unwrap();
        assert_eq!(name.as_bytes(), b"app");
        assert_eq!((pid, deadline), (3, 7));
        assert_eq!(supervisor.next_dependency_stop(3), None);
        supervisor.stop_acknowledged(b"app", 3).unwrap();
        assert_eq!(supervisor.stop_acknowledged_for(b"app", 3), Ok(true));
        assert_eq!(supervisor.state(b"app"), Ok(ServiceState::Stopping));
        assert_eq!(supervisor.next_dependency_stop(4), None);
        assert_eq!(
            supervisor.process_exited(b"app", 3, true, 4),
            Ok(ServiceState::Stopped)
        );

        let (name, pid, deadline) = supervisor.next_dependency_stop(5).unwrap();
        assert_eq!(name.as_bytes(), b"middleware");
        assert_eq!((pid, deadline), (2, 10));
        supervisor.stop_acknowledged(b"middleware", 2).unwrap();
        assert_eq!(supervisor.next_dependency_stop(10), None);
        assert_eq!(
            supervisor.process_exited(b"middleware", 2, true, 11),
            Ok(ServiceState::Stopped)
        );
        assert_eq!(supervisor.next_dependency_stop(12), None);
        assert_eq!(supervisor.state(b"network"), Ok(ServiceState::Failed));
    }

    #[test]
    fn shutdown_is_reverse_dependency_order_and_has_deadlines() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"network", &[])).unwrap();
        supervisor.add(manifest(b"app", &[b"network"])).unwrap();
        supervisor.mark_started(b"network", 1, 0).unwrap();
        supervisor.mark_started(b"app", 2, 0).unwrap();
        let (name, pid, deadline) = supervisor.next_stop(10).unwrap();
        assert_eq!(name.as_bytes(), b"app");
        assert_eq!((pid, deadline), (2, 15));
        assert_eq!(supervisor.shutdown_timeout(14), None);
        assert_eq!(supervisor.shutdown_timeout(15).unwrap().1, 2);
        supervisor.stop_acknowledged(b"app", 2).unwrap();
        assert_eq!(supervisor.next_stop(16), None);
        assert_eq!(
            supervisor.process_exited(b"app", 2, true, 16),
            Ok(ServiceState::Stopped)
        );
        let (name, pid, _) = supervisor.next_stop(17).unwrap();
        assert_eq!((name.as_bytes(), pid), (b"network".as_slice(), 1));
        supervisor.stop_acknowledged(b"network", 1).unwrap();
        assert_eq!(
            supervisor.process_exited(b"network", 1, true, 18),
            Ok(ServiceState::Stopped)
        );
        assert!(supervisor.shutdown_complete());
    }

    #[test]
    fn stop_acknowledgement_does_not_release_pid_before_process_exit() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"svc", &[])).unwrap();
        supervisor.mark_started(b"svc", 44, 0).unwrap();
        let (_, pid, _) = supervisor.next_stop(1).unwrap();
        assert_eq!(pid, 44);
        assert_eq!(
            supervisor.stop_acknowledged(b"svc", 45),
            Err(Error::StaleProcess)
        );
        supervisor.stop_acknowledged(b"svc", 44).unwrap();
        assert_eq!(
            supervisor.stop_acknowledged(b"svc", 44),
            Err(Error::InvalidState)
        );
        assert_eq!(supervisor.stop_acknowledged_for(b"svc", 44), Ok(true));
        assert_eq!(supervisor.stop_requested(b"svc", 44), Ok(true));
        assert_eq!(supervisor.state(b"svc"), Ok(ServiceState::Stopping));
        assert_eq!(supervisor.shutdown_complete(), false);
        assert_eq!(
            supervisor.process_exited(b"svc", 44, true, 2),
            Ok(ServiceState::Stopped)
        );
        assert_eq!(supervisor.shutdown_complete(), true);
    }

    #[test]
    fn forced_stop_must_match_outstanding_pid_before_shutdown_advances() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"network", &[])).unwrap();
        supervisor.add(manifest(b"app", &[b"network"])).unwrap();
        supervisor.mark_started(b"network", 11, 0).unwrap();
        supervisor.mark_started(b"app", 22, 0).unwrap();
        assert_eq!(
            supervisor.process_exited(b"network", 11, false, 1),
            Ok(ServiceState::Failed)
        );
        let (name, pid, deadline) = supervisor.next_dependency_stop(2).unwrap();
        assert_eq!((name.as_bytes(), pid, deadline), (b"app".as_slice(), 22, 7));
        assert_eq!(supervisor.shutdown_timeout(6), None);
        assert_eq!(supervisor.shutdown_timeout(7).unwrap().1, 22);
        assert_eq!(
            supervisor.stop_force_reaped(b"app", 23),
            Err(Error::StaleProcess)
        );
        assert_eq!(supervisor.next_dependency_stop(8), None);
        supervisor.stop_force_reaped(b"app", 22).unwrap();
        assert_eq!(supervisor.state(b"app"), Ok(ServiceState::Stopped));
        assert_eq!(supervisor.next_dependency_stop(9), None);
    }

    #[test]
    fn shutdown_cancels_pending_restarts_and_suppresses_respawn() {
        let mut supervisor = Supervisor::new();
        supervisor
            .add(ServiceManifest {
                name: b"svc",
                dependencies: &[],
                restart: RestartPolicy::OnFailure {
                    max_restarts: 3,
                    initial_backoff: 2,
                    max_backoff: 8,
                },
                health_timeout_ticks: 10,
                shutdown_timeout_ticks: 5,
            })
            .unwrap();
        supervisor.add(manifest(b"unused", &[])).unwrap();
        supervisor.mark_started(b"svc", 4, 0).unwrap();
        supervisor.begin_shutdown();
        assert_eq!(supervisor.state(b"unused"), Ok(ServiceState::Stopped));
        assert_eq!(
            supervisor.process_exited(b"svc", 4, false, 1),
            Ok(ServiceState::Stopped)
        );
        assert_eq!(supervisor.next_startable(u64::MAX), None);
        assert!(supervisor.shutdown_complete());
    }

    #[test]
    fn duplicate_names_and_invalid_restart_policy_are_rejected() {
        let mut supervisor = Supervisor::new();
        supervisor.add(manifest(b"svc", &[])).unwrap();
        assert_eq!(supervisor.add(manifest(b"svc", &[])), Err(Error::Duplicate));
        assert_eq!(
            supervisor.add(ServiceManifest {
                name: b"bad",
                dependencies: &[],
                restart: RestartPolicy::OnFailure {
                    max_restarts: 2,
                    initial_backoff: 0,
                    max_backoff: 1
                },
                health_timeout_ticks: 10,
                shutdown_timeout_ticks: 5,
            }),
            Err(Error::InvalidState)
        );
    }
}
