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
    Error as ProcessError, ExitStatus, Limits, Pid, ProcHandle, ProcessEnv, ProcessTable,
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

#[derive(Debug)]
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


#[cfg(test)]
mod tests {
    use super::*;
    use super::super::ServiceState;
    use crate::d6::{
        capability::Rights,
        handle::Handle,
        ipc_wait::Env,
        service::{Access, RestartHandler, RestartPolicy as D6RestartPolicy, ServiceLimits},
    };
    use crate::process::{Limits, ProcHandle, ProcState};
    use crate::thread::Handle as ThreadHandle;

    struct FakeProcessEnv;
    impl ProcessEnv for FakeProcessEnv {}

    struct FakeThreads;
    impl ServiceThreadFactory for FakeThreads {
        type Error = ();
        fn create_service_thread(&mut self, _: ServiceId) -> Result<ThreadHandle, Self::Error> {
            Ok(ThreadHandle(44))
        }
        fn discard_unowned_thread(&mut self, _: ThreadHandle) {}
    }

    struct FailingThreads;
    impl ServiceThreadFactory for FailingThreads {
        type Error = ();
        fn create_service_thread(&mut self, _: ServiceId) -> Result<ThreadHandle, Self::Error> {
            Err(())
        }
        fn discard_unowned_thread(&mut self, _: ThreadHandle) {}
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum IpcFailure {
        RegisterProcess,
        GrantDirectory,
        Listener,
        RegisterService,
        AuthorizeRestart,
    }

    struct FakeIpc {
        fail: Option<IpcFailure>,
        process_exits: u8,
        restart_authorizations: u8,
        registrations: u8,
    }

    impl FakeIpc {
        fn new() -> Self {
            Self {
                fail: None,
                process_exits: 0,
                restart_authorizations: 0,
                registrations: 0,
            }
        }
        fn check(&self, at: IpcFailure) -> Result<(), IpcFailure> {
            if self.fail == Some(at) { Err(at) } else { Ok(()) }
        }
    }

    impl ServiceIpcBackend<Env<'static, 2, 2>> for FakeIpc {
        type Error = IpcFailure;

        fn register_process(&mut self, _: Pid) -> Result<(), Self::Error> {
            self.check(IpcFailure::RegisterProcess)
        }
        fn grant_service_directory(&mut self, _: Pid, rights: Rights) -> Result<Handle, Self::Error> {
            assert_eq!(rights, Rights::REGISTER);
            self.check(IpcFailure::GrantDirectory)?;
            Ok(Handle(1))
        }
        fn create_service_listener(
            &mut self,
            _: &mut Env<'static, 2, 2>,
            _: Pid,
        ) -> Result<Handle, Self::Error> {
            self.check(IpcFailure::Listener)?;
            Ok(Handle(2))
        }
        fn register_listener_service(
            &mut self,
            _: Pid,
            directory: Handle,
            _: &[u8],
            listener: Handle,
            _: D6RestartPolicy,
            _: Access,
            _: ServiceLimits,
        ) -> Result<(D6ServiceId, Handle), Self::Error> {
            assert_eq!(directory, Handle(1));
            assert_eq!(listener, Handle(2));
            self.check(IpcFailure::RegisterService)?;
            self.registrations += 1;
            Ok((D6ServiceId(9), Handle(3)))
        }
        fn authorize_service_restart(&mut self, _: &[u8], _: Owner) -> Result<(), Self::Error> {
            self.check(IpcFailure::AuthorizeRestart)?;
            self.restart_authorizations += 1;
            Ok(())
        }
        fn service_process_exited(
            &mut self,
            _: &mut Env<'static, 2, 2>,
            _: Pid,
            _: bool,
            _: &mut dyn RestartHandler,
        ) -> Result<(), Self::Error> {
            self.process_exits += 1;
            Ok(())
        }
    }

    fn policy() -> RestartPolicy {
        RestartPolicy::OnFailure {
            max_restarts: 2,
            initial_backoff: 1,
            max_backoff: 8,
        }
    }

    #[test]
    fn generic_elf_service_is_published_only_after_d5_and_d6_succeed() {
        let mut services = ServiceTable::<4>::new();
        let mut processes = ProcessTable::<4>::new();
        let mut process_env = FakeProcessEnv;
        let mut threads = FakeThreads;
        let mut ipc = FakeIpc::new();
        let mut ipc_env = Env::<'static, 2, 2>::new();
        let managed = launch_registered_service(
            &mut services, &mut processes, &mut process_env, &mut threads,
            &mut ipc, &mut ipc_env, b"echo", None, Limits, 0x1000,
            b"ELF64", 0, policy(), Access::Open, ServiceLimits::DEFAULT,
        ).unwrap();
        assert_eq!(managed.id, managed.spawned.service);
        assert_eq!(managed.d6_service, D6ServiceId(9));
        assert_eq!(managed.directory, Handle(1));
        assert_eq!(managed.listener, Handle(2));
        assert_eq!(managed.management, Handle(3));
        assert_eq!(services.state(managed.id), Ok(ServiceState::Running));
        assert_eq!(processes.spawn_calls, 1);
        assert_eq!(processes.exit_calls, 0);
        assert_eq!(ipc.registrations, 1);
        assert_eq!(services.check_invariants(), Ok(()));
    }

    #[test]
    fn d6_registration_failure_rolls_back_both_owners() {
        let mut services = ServiceTable::<4>::new();
        let mut processes = ProcessTable::<4>::new();
        let mut process_env = FakeProcessEnv;
        let mut threads = FakeThreads;
        let mut ipc = FakeIpc::new();
        ipc.fail = Some(IpcFailure::RegisterService);
        let mut ipc_env = Env::<'static, 2, 2>::new();
        let result = launch_registered_service(
            &mut services, &mut processes, &mut process_env, &mut threads,
            &mut ipc, &mut ipc_env, b"echo", None, Limits, 0x1000,
            b"ELF64", 0, policy(), Access::Open, ServiceLimits::DEFAULT,
        );
        assert!(matches!(result, Err(ServiceRuntimeError::Ipc(IpcFailure::RegisterService))));
        assert_eq!(processes.exit_calls, 1);
        assert_eq!(ipc.process_exits, 1);
        assert_eq!(services.state(ServiceId { slot: 0, generation: 0 }), Ok(ServiceState::Stopping));
        assert_eq!(services.check_invariants(), Ok(()));
    }

    #[test]
    fn d5_thread_failure_releases_unpublished_service_reservation() {
        let mut services = ServiceTable::<4>::new();
        let mut processes = ProcessTable::<4>::new();
        let mut process_env = FakeProcessEnv;
        let mut threads = FailingThreads;
        let mut ipc = FakeIpc::new();
        let mut ipc_env = Env::<'static, 2, 2>::new();
        let result = launch_registered_service(
            &mut services, &mut processes, &mut process_env, &mut threads,
            &mut ipc, &mut ipc_env, b"echo", None, Limits, 0x1000,
            b"ELF64", 0, policy(), Access::Open, ServiceLimits::DEFAULT,
        );
        assert!(matches!(result, Err(ServiceRuntimeError::Spawn(SpawnError::Thread(())))));
        assert_eq!(processes.exit_calls, 1);
        assert_eq!(services.live(), 0);
        assert_eq!(services.check_invariants(), Ok(()));
    }

    #[test]
    fn d6_restart_bridge_uses_kservice_bounded_restart_policy() {
        let mut services = ServiceTable::<4>::new();
        let id = services.register(b"echo", ProcHandle(2), Pid(11), policy()).unwrap();
        services.mark_running(id, Pid(11)).unwrap();
        let name = ServiceName::new(b"echo").unwrap();
        let mut bridge = D6RestartBridge::new(&services, ExitKind::Crash);
        assert!(bridge.request_restart(&name, 1));
        assert!(!bridge.request_restart(&name, 2));
        assert!(!bridge.request_restart(&name, 3));
        let mut never = ServiceTable::<4>::new();
        let never_id = never.register(b"one", ProcHandle(3), Pid(12), RestartPolicy::Never).unwrap();
        never.mark_running(never_id, Pid(12)).unwrap();
        let mut no_restart = D6RestartBridge::new(&never, ExitKind::Crash);
        assert!(!no_restart.request_restart(&ServiceName::new(b"one").unwrap(), 1));
    }

    #[test]
    fn restart_rebinds_d6_owner_without_changing_service_identity() {
        let mut services = ServiceTable::<4>::new();
        let id = services.register(b"echo", ProcHandle(2), Pid(11), policy()).unwrap();
        services.mark_running(id, Pid(11)).unwrap();
        let mut processes = ProcessTable::<4>::new();
        processes.set_state(ProcHandle(2), ProcState::Zombie);
        let request = services.process_reaped(id, &processes, ExitKind::Crash, 10).unwrap().unwrap();
        let mut process_env = FakeProcessEnv;
        let mut threads = FakeThreads;
        let mut ipc = FakeIpc::new();
        let mut ipc_env = Env::<'static, 2, 2>::new();
        let due = request.not_before;
        let managed = launch_registered_restart(
            &mut services, &mut processes, &mut process_env, &mut threads,
            &mut ipc, &mut ipc_env, request, due, D6ServiceId(9),
            None, Limits, 0x1000, b"ELF64", 0, Access::Open, ServiceLimits::DEFAULT,
        ).unwrap();
        assert_eq!(managed.id, id);
        assert_eq!(managed.d6_service, D6ServiceId(9));
        assert_eq!(ipc.restart_authorizations, 1);
        assert_eq!(services.state(id), Ok(ServiceState::Running));
        assert_eq!(services.pid(id), Ok(managed.spawned.pid));
        assert_eq!(services.check_invariants(), Ok(()));
    }
}
