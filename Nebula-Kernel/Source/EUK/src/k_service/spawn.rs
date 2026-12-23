//! D5-backed service ELF creation. The scheduler adapter must allocate a real kernel thread;
//! D5 owns the address space, image loading, process identity and initial ring-3 frame.
use super::ServiceId;
use crate::elf::LoadedImage;
use crate::process::{
    Error as ProcessError, ExitStatus, Limits, Pid, ProcHandle, ProcessEnv, ProcessTable,
};
use crate::thread::Handle;
use crate::tls::TlsContext;

pub trait ServiceThreadFactory {
    type Error;
    fn create_service_thread(&mut self, service: ServiceId) -> Result<Handle, Self::Error>;
    fn discard_unowned_thread(&mut self, thread: Handle);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnedService {
    pub service: ServiceId,
    pub process: ProcHandle,
    pub pid: Pid,
    pub thread: Handle,
    pub image: LoadedImage,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SpawnError<E> {
    Process(ProcessError),
    Thread(E),
    Attach(ProcessError),
    Launch(ProcessError),
    Cleanup(ProcessError),
}

/// Loads an actual static ELF64 image into a new D5-owned address space, creates a scheduler
/// thread through the architecture adapter, attaches it to the process and prepares its validated
/// ring-3 entry frame. Any partial failure is rolled back through D5; an unowned thread is
/// explicitly discarded by the scheduler adapter.
pub fn spawn_elf_service<const P: usize, E: ProcessEnv, T: ServiceThreadFactory>(
    processes: &mut ProcessTable<P>,
    env: &mut E,
    threads: &mut T,
    service: ServiceId,
    parent: Option<ProcHandle>,
    limits: Limits,
    kernel_pml4: u64,
    image: &[u8],
    user_arg: u64,
) -> Result<SpawnedService, SpawnError<T::Error>> {
    let (process, loaded) = processes
        .spawn_elf(env, parent, limits, kernel_pml4, image)
        .map_err(SpawnError::Process)?;
    let pid = match processes.pid(process) {
        Ok(pid) => pid,
        Err(error) => {
            processes
                .exit(env, process, ExitStatus::Code(-1))
                .map_err(SpawnError::Cleanup)?;
            return Err(SpawnError::Process(error));
        }
    };
    let thread = match threads.create_service_thread(service) {
        Ok(thread) => thread,
        Err(error) => {
            processes
                .exit(env, process, ExitStatus::Code(-1))
                .map_err(SpawnError::Cleanup)?;
            return Err(SpawnError::Thread(error));
        }
    };
    if let Err(error) = processes.add_thread(process, thread, None, TlsContext::default()) {
        threads.discard_unowned_thread(thread);
        processes
            .exit(env, process, ExitStatus::Code(-1))
            .map_err(SpawnError::Cleanup)?;
        return Err(SpawnError::Attach(error));
    }
    if let Err(error) = processes.prepare_launch(process, thread, &loaded, user_arg) {
        processes
            .exit(env, process, ExitStatus::Code(-1))
            .map_err(SpawnError::Cleanup)?;
        return Err(SpawnError::Launch(error));
    }
    Ok(SpawnedService {
        service,
        process,
        pid,
        thread,
        image: loaded,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum RestartLaunchError<E> {
    NotDue,
    Spawn(SpawnError<E>),
    Bind(super::ServiceError),
    State(super::ServiceError),
    Cleanup(ProcessError),
}

/// Executes one due restart request using the same D5 ELF loader and scheduler-thread adapter as
/// initial service creation. The service identity is rebound only after the replacement process
/// has a valid address space, thread record and prepared ring-3 frame.
pub fn launch_due_restart<
    const N: usize,
    const P: usize,
    E: ProcessEnv,
    T: ServiceThreadFactory,
>(
    services: &mut super::ServiceTable<N>,
    processes: &mut ProcessTable<P>,
    env: &mut E,
    threads: &mut T,
    request: super::RestartRequest,
    now: u64,
    parent: Option<ProcHandle>,
    limits: Limits,
    kernel_pml4: u64,
    image: &[u8],
    user_arg: u64,
) -> Result<SpawnedService, RestartLaunchError<T::Error>> {
    if now < request.not_before {
        return Err(RestartLaunchError::NotDue);
    }
    let spawned = spawn_elf_service(
        processes,
        env,
        threads,
        request.id,
        parent,
        limits,
        kernel_pml4,
        image,
        user_arg,
    )
    .map_err(RestartLaunchError::Spawn)?;
    if let Err(error) = services.bind_restart(request, spawned.process, spawned.pid) {
        processes
            .exit(env, spawned.process, ExitStatus::Code(-1))
            .map_err(RestartLaunchError::Cleanup)?;
        return Err(RestartLaunchError::Bind(error));
    }
    if let Err(error) = services.mark_running(request.id, spawned.pid) {
        processes
            .exit(env, spawned.process, ExitStatus::Code(-1))
            .map_err(RestartLaunchError::Cleanup)?;
        return Err(RestartLaunchError::State(error));
    }
    Ok(spawned)
}

#[derive(Debug, PartialEq, Eq)]
pub enum LaunchServiceError<E> {
    Reserve(super::ServiceError),
    Spawn(SpawnError<E>),
    ReservationCleanup(super::ServiceError),
    Commit(super::ServiceError),
    ProcessCleanup(ProcessError),
    State(super::ServiceError),
}

/// Transactional initial launch for a named service. The service identity is reserved before
/// D5 allocates a process, so the scheduler thread receives a stable ServiceId without guessing
/// a free slot. Any failed stage rolls back the reservation and/or D5 process.
pub fn launch_service<const N: usize, const P: usize, E: ProcessEnv, T: ServiceThreadFactory>(
    services: &mut super::ServiceTable<N>,
    processes: &mut ProcessTable<P>,
    env: &mut E,
    threads: &mut T,
    name: &[u8],
    policy: super::RestartPolicy,
    parent: Option<ProcHandle>,
    limits: Limits,
    kernel_pml4: u64,
    image: &[u8],
    user_arg: u64,
) -> Result<SpawnedService, LaunchServiceError<T::Error>> {
    let reservation = services
        .reserve(name, policy)
        .map_err(LaunchServiceError::Reserve)?;
    let spawned = match spawn_elf_service(
        processes,
        env,
        threads,
        reservation.id(),
        parent,
        limits,
        kernel_pml4,
        image,
        user_arg,
    ) {
        Ok(spawned) => spawned,
        Err(error) => {
            services
                .cancel_reservation(reservation)
                .map_err(LaunchServiceError::ReservationCleanup)?;
            return Err(LaunchServiceError::Spawn(error));
        }
    };
    if let Err(error) = services.commit_reservation(reservation, spawned.process, spawned.pid) {
        processes
            .exit(env, spawned.process, ExitStatus::Code(-1))
            .map_err(LaunchServiceError::ProcessCleanup)?;
        services
            .cancel_reservation(reservation)
            .map_err(LaunchServiceError::ReservationCleanup)?;
        return Err(LaunchServiceError::Commit(error));
    }
    if let Err(error) = services.mark_running(spawned.service, spawned.pid) {
        processes
            .exit(env, spawned.process, ExitStatus::Code(-1))
            .map_err(LaunchServiceError::ProcessCleanup)?;
        return Err(LaunchServiceError::State(error));
    }
    Ok(spawned)
}
