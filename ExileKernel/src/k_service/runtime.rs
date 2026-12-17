//! Transactional K-SERVICE composition over the existing D5 process owner and D6 service broker.
//!
//! The caller supplies the architecture scheduler's `ServiceThreadFactory` and the D6 wait
//! environment. This module does not create another process table, IPC implementation or runqueue.
//! A service identity is reserved before D5 allocates its initial thread, then published only
//! after D5 launch and D6 directory/listener registration have succeeded.

use super::{
    ExitKind, RestartPolicy, RestartRequest, ServiceError, ServiceId, ServiceTable,
    ServiceThreadFactory, SpawnError, SpawnedService, spawn_elf_service,
};
use crate::d6::{
    capability::Rights,
    handle::Handle,
    ipc_wait::Env as IpcEnv,
    object::Owner,
    service::{
        Access, RestartHandler, RestartPolicy as D6RestartPolicy, ServiceId as D6ServiceId,
        ServiceLimits, ServiceName,
    },
};
use crate::process::{
    ExitStatus, Limits, Pid, ProcHandle, ProcessEnv, ProcessError, ProcessTable,
};

/// D6 operations required by the generic service launcher. K3IpcRuntime is the production
/// implementation; the trait also permits deterministic failure-injection tests.
pub trait ServiceIpcBackend<E> {
    type Error;

    fn register_process(&mut self, pid: Pid) -> Result<(), Self::Error>;
    fn grant_service_directory(
        &mut self,
        pid: Pid,
        rights: Rights,
    ) -> Result<Handle, Self::Error>;
    fn create_service_listener(
        &mut self,
        env: &mut E,
        pid: Pid,
    ) -> Result<Handle, Self::Error>;
    fn register_listener_service(
        &mut self,
        pid: Pid,
        directory: Handle,
        name: &[u8],
        listener: Handle,
        policy: D6RestartPolicy,
        access: Access,
        limits: ServiceLimits,
    ) -> Result<(D6ServiceId, Handle), Self::Error>;
    fn authorize_service_restart(
        &mut self,
        name: &[u8],
        owner: Owner,
    ) -> Result<(), Self::Error>;
    fn service_process_exited(
        &mut self,
        env: &mut E,
        pid: Pid,
        failed: bool,
        handler: &mut dyn RestartHandler,
    ) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum ServiceRuntimeError<TE, IE> {
    Service(ServiceError),
    Spawn(SpawnError<TE>),
    Ipc(IE),
    CleanupIpc(IE),
    CleanupProcess(ProcessError),
    CleanupState(ServiceError),
    NotDue,
    D6IdentityMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManagedService {
    pub id: ServiceId,
    pub spawned: SpawnedService,
    pub directory: Handle,
    pub listener: Handle,
    pub d6_service: D6ServiceId,
    pub management: Handle,
}

fn d6_policy(policy: RestartPolicy) -> D6RestartPolicy {
    match policy {
        RestartPolicy::Never => D6RestartPolicy::Never,
        RestartPolicy::OnFailure { max_restarts, .. } => {
            D6RestartPolicy::OnFailure { max: max_restarts }
        }
        RestartPolicy::Always { max_restarts, .. } => {
            D6RestartPolicy::Always { max: max_restarts }
        }
    }
}

fn rollback_start<const N: usize, const P: usize, E, TE, IE, T, I>(
    services: &mut ServiceTable<N>,
    processes: &mut ProcessTable<P>,
    process_env: &mut E,
    threads: &mut T,
    ipc: &mut I,
    ipc_env: &mut IE,
    id: ServiceId,
    spawned: SpawnedService,
    d6_registered: bool,
) -> Result<(), ServiceRuntimeError<TE, I::Error>>
where
    E: ProcessEnv,
    T: ServiceThreadFactory<Error = TE>,
    I: ServiceIpcBackend<IE>,
{
    let state_result = services.mark_start_failed(id, spawned.pid);
    let mut ipc_result = Ok(());
    if d6_registered {
        let mut no_restart = crate::d6::service::NoRestart;
        ipc_result = ipc
            .service_process_exited(ipc_env, spawned.pid, true, &mut no_restart)
            .map_err(ServiceRuntimeError::CleanupIpc);
    }
    let process_result = processes
        .exit(process_env, spawned.process, ExitStatus::Code(-1))
        .map_err(ServiceRuntimeError::CleanupProcess);
    state_result.map_err(ServiceRuntimeError::CleanupState)?;
    ipc_result?;
    process_result?;
    let _ = threads; // D5 now owns the thread; process exit performs its normal teardown.
    Ok(())
}

/// Launch an arbitrary ELF service through D5, then publish it through D6. The service name is
/// reserved before thread creation so the scheduler factory receives the final generation-safe
/// ServiceId. D6 publication is transactional: any failure withdraws the D6 process and exits
/// the D5 process; the K-SERVICE record remains Stopping until D5 reports it reaped.
pub fn launch_registered_service<
    'a,
    const N: usize,
    const P: usize,
    const EN: usize,
    const ES: usize,
    E: ProcessEnv,
    T: ServiceThreadFactory,
    I: ServiceIpcBackend<IpcEnv<'a, EN, ES>>,
>(
    services: &mut ServiceTable<N>,
    processes: &mut ProcessTable<P>,
    process_env: &mut E,
    threads: &mut T,
    ipc: &mut I,
    ipc_env: &mut IpcEnv<'a, EN, ES>,
    name: &[u8],
    parent: Option<ProcHandle>,
    limits: Limits,
    kernel_pml4: u64,
    image: &[u8],
    user_arg: u64,
    restart_policy: RestartPolicy,
    access: Access,
    service_limits: ServiceLimits,
) -> Result<ManagedService, ServiceRuntimeError<T::Error, I::Error>> {
    let id = services
        .reserve(name, restart_policy)
        .map_err(ServiceRuntimeError::Service)?;
    let spawned = match spawn_elf_service(
        processes,
        process_env,
        threads,
        id,
        parent,
        limits,
        kernel_pml4,
        image,
        user_arg,
    ) {
        Ok(spawned) => spawned,
        Err(error) => {
            services
                .abort_reservation(id)
                .map_err(ServiceRuntimeError::Service)?;
            return Err(ServiceRuntimeError::Spawn(error));
        }
    };
    if let Err(error) = services.bind_reservation(id, spawned.process, spawned.pid) {
        processes
            .exit(process_env, spawned.process, ExitStatus::Code(-1))
            .map_err(ServiceRuntimeError::CleanupProcess)?;
        services
            .abort_reservation(id)
            .map_err(ServiceRuntimeError::CleanupState)?;
        return Err(ServiceRuntimeError::Service(error));
    }

    if let Err(error) = ipc.register_process(spawned.pid) {
        rollback_start(
            services, processes, process_env, threads, ipc, ipc_env, id, spawned, false,
        )?;
        return Err(ServiceRuntimeError::Ipc(error));
    }
    let directory = match ipc.grant_service_directory(spawned.pid, Rights::REGISTER) {
        Ok(handle) => handle,
        Err(error) => {
            rollback_start(
                services, processes, process_env, threads, ipc, ipc_env, id, spawned, true,
            )?;
            return Err(ServiceRuntimeError::Ipc(error));
        }
    };
    let listener = match ipc.create_service_listener(ipc_env, spawned.pid) {
        Ok(handle) => handle,
        Err(error) => {
            rollback_start(
                services, processes, process_env, threads, ipc, ipc_env, id, spawned, true,
            )?;
            return Err(ServiceRuntimeError::Ipc(error));
        }
    };
    let (d6_service, management) = match ipc.register_listener_service(
        spawned.pid,
        directory,
        name,
        listener,
        d6_policy(restart_policy),
        access,
        service_limits,
    ) {
        Ok(binding) => binding,
        Err(error) => {
            rollback_start(
                services, processes, process_env, threads, ipc, ipc_env, id, spawned, true,
            )?;
            return Err(ServiceRuntimeError::Ipc(error));
        }
    };
    if let Err(error) = services.mark_running(id, spawned.pid) {
        rollback_start(
            services, processes, process_env, threads, ipc, ipc_env, id, spawned, true,
        )?;
        return Err(ServiceRuntimeError::Service(error));
    }
    Ok(ManagedService {
        id,
        spawned,
        directory,
        listener,
        d6_service,
        management,
    })
}

/// D6 asks this bridge whether a service restart is allowed. The K-SERVICE table owns the
/// bounded restart policy; D5 reaping and backoff scheduling are performed separately.
pub struct D6RestartBridge<'a, const N: usize> {
    services: &'a ServiceTable<N>,
    kind: ExitKind,
}

impl<'a, const N: usize> D6RestartBridge<'a, N> {
    pub const fn new(services: &'a ServiceTable<N>, kind: ExitKind) -> Self {
        Self { services, kind }
    }
}

impl<const N: usize> RestartHandler for D6RestartBridge<'_, N> {
    fn request_restart(&mut self, name: &ServiceName, attempt: u8) -> bool {
        self.services
            .restart_permitted(name.as_bytes(), self.kind, attempt)
    }
}

/// Start a due replacement for a service whose previous D5 process is already Zombie and whose
/// D6 service name is in Restarting state. The existing D6 service identity must be preserved.
pub fn launch_registered_restart<
    'a,
    const N: usize,
    const P: usize,
    const EN: usize,
    const ES: usize,
    E: ProcessEnv,
    T: ServiceThreadFactory,
    I: ServiceIpcBackend<IpcEnv<'a, EN, ES>>,
>(
    services: &mut ServiceTable<N>,
    processes: &mut ProcessTable<P>,
    process_env: &mut E,
    threads: &mut T,
    ipc: &mut I,
    ipc_env: &mut IpcEnv<'a, EN, ES>,
    request: RestartRequest,
    now: u64,
    expected_d6_service: D6ServiceId,
    parent: Option<ProcHandle>,
    limits: Limits,
    kernel_pml4: u64,
    image: &[u8],
    user_arg: u64,
    access: Access,
    service_limits: ServiceLimits,
) -> Result<ManagedService, ServiceRuntimeError<T::Error, I::Error>> {
    if now < request.not_before {
        return Err(ServiceRuntimeError::NotDue);
    }
    let policy = services
        .policy(request.id)
        .map_err(ServiceRuntimeError::Service)?;
    let spawned = spawn_elf_service(
        processes,
        process_env,
        threads,
        request.id,
        parent,
        limits,
        kernel_pml4,
        image,
        user_arg,
    )
    .map_err(ServiceRuntimeError::Spawn)?;
    if let Err(error) = services.bind_restart(request, spawned.process, spawned.pid) {
        processes
            .exit(process_env, spawned.process, ExitStatus::Code(-1))
            .map_err(ServiceRuntimeError::CleanupProcess)?;
        return Err(ServiceRuntimeError::Service(error));
    }
    if let Err(error) = ipc.register_process(spawned.pid) {
        rollback_start(
            services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, false,
        )?;
        return Err(ServiceRuntimeError::Ipc(error));
    }
    let directory = match ipc.grant_service_directory(spawned.pid, Rights::REGISTER) {
        Ok(handle) => handle,
        Err(error) => {
            rollback_start(
                services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, true,
            )?;
            return Err(ServiceRuntimeError::Ipc(error));
        }
    };
    let listener = match ipc.create_service_listener(ipc_env, spawned.pid) {
        Ok(handle) => handle,
        Err(error) => {
            rollback_start(
                services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, true,
            )?;
            return Err(ServiceRuntimeError::Ipc(error));
        }
    };
    let owner = Owner::from_pid(spawned.pid).map_err(|_| ServiceRuntimeError::Service(ServiceError::InvalidOwner))?;
    if let Err(error) = ipc.authorize_service_restart(request.name.as_bytes(), owner) {
        rollback_start(
            services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, true,
        )?;
        return Err(ServiceRuntimeError::Ipc(error));
    }
    let (d6_service, management) = match ipc.register_listener_service(
        spawned.pid,
        directory,
        request.name.as_bytes(),
        listener,
        d6_policy(policy),
        access,
        service_limits,
    ) {
        Ok(binding) => binding,
        Err(error) => {
            rollback_start(
                services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, true,
            )?;
            return Err(ServiceRuntimeError::Ipc(error));
        }
    };
    if d6_service != expected_d6_service {
        rollback_start(
            services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, true,
        )?;
        return Err(ServiceRuntimeError::D6IdentityMismatch);
    }
    if let Err(error) = services.mark_running(request.id, spawned.pid) {
        rollback_start(
            services, processes, process_env, threads, ipc, ipc_env, request.id, spawned, true,
        )?;
        return Err(ServiceRuntimeError::Service(error));
    }
    Ok(ManagedService {
        id: request.id,
        spawned,
        directory,
        listener,
        d6_service,
        management,
    })
}
