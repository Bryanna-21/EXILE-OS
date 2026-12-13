//! K3 process-manager integration over the authoritative D5 ProcessTable.
//!
//! This wrapper owns no second process registry. It delegates ELF loading, process identity,
//! thread ownership, launch-frame validation, fault exit and resource reclamation to D5.
//! Scheduler thread creation and ProcessEnv synchronization remain the caller's responsibility.
use crate::{
    address_space::AddressSpace,
    d6::object::{Error as IpcError, Owner},
    g4::image::ExecutableImage,
    process::{
        Error as ProcessError, ExitStatus, Launch, Limits, Pid, ProcHandle, ProcState,
        ProcessEnv, ProcessTable, SwitchContext, Usage,
    },
    thread::Handle,
    tls::TlsContext,
};
use super::ipc_runtime::K3IpcRuntime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum K3ProcessIpcError {
    Process(ProcessError),
    Ipc(IpcError),
}

/// Fixed-capacity K3 process owner; D5 remains the sole process/address-space state machine.
pub struct K3ProcessManager<const P: usize> {
    table: ProcessTable<P>,
}

impl<const P: usize> Default for K3ProcessManager<P> {
    fn default() -> Self { Self::new() }
}

impl<const P: usize> K3ProcessManager<P> {
    pub fn new() -> Self { Self { table: ProcessTable::new() } }

    pub fn live(&self) -> usize { self.table.live() }
    pub fn root(&self) -> Option<ProcHandle> { self.table.root() }
    pub fn pid(&self, process: ProcHandle) -> Result<Pid, ProcessError> {
        self.table.pid(process)
    }
    pub fn state(&self, process: ProcHandle) -> Result<ProcState, ProcessError> {
        self.table.state(process)
    }
    pub fn parent(&self, process: ProcHandle) -> Result<Option<ProcHandle>, ProcessError> {
        self.table.parent(process)
    }
    pub fn exit_status(&self, process: ProcHandle) -> Result<Option<ExitStatus>, ProcessError> {
        self.table.exit_status(process)
    }
    pub fn space(&self, process: ProcHandle) -> Result<Option<&AddressSpace>, ProcessError> {
        self.table.space(process)
    }
    pub fn threads(&self, process: ProcHandle) -> Result<impl Iterator<Item = Handle> + '_, ProcessError> {
        self.table.threads(process)
    }
    pub fn usage(&self, process: ProcHandle) -> Result<Usage, ProcessError> {
        self.table.usage(process)
    }
    pub fn owner_of(&self, thread: Handle) -> Option<ProcHandle> {
        self.table.owner_of(thread)
    }
    /// Generation-bound process identity for a live scheduler thread.
    pub fn live_owner_identity(&self, thread: Handle) -> Option<(u64, u32)> {
        self.table.live_owner_identity(thread)
    }

    /// Creates a process that owns an already loaded D5 address space.
    pub fn create(
        &mut self,
        parent: Option<ProcHandle>,
        limits: Limits,
        space: AddressSpace,
    ) -> Result<ProcHandle, (ProcessError, AddressSpace)> {
        self.table.create(parent, limits, space)
    }

    /// Adopts an address space populated by the strict G4 loader into D5 process ownership.
    /// The caller retains responsibility for destroying the returned space if adoption fails.
    pub fn adopt_g4_space(
        &mut self,
        parent: Option<ProcHandle>,
        limits: Limits,
        space: AddressSpace,
    ) -> Result<ProcHandle, (ProcessError, AddressSpace)> {
        self.table.create(parent, limits, space)
    }

    /// D5 validates and stores the first-entry frame using the G4-validated executable image.
    pub fn prepare_launch(
        &mut self,
        process: ProcHandle,
        thread: Handle,
        image: &ExecutableImage,
        argument: u64,
    ) -> Result<(), ProcessError> {
        self.table.prepare_launch(process, thread, &image.loaded, argument)
    }

    pub fn add_thread(
        &mut self,
        process: ProcHandle,
        thread: Handle,
        tls_key: Option<u64>,
        tls: TlsContext,
    ) -> Result<(), ProcessError> {
        self.table.add_thread(process, thread, tls_key, tls)
    }

    pub fn prepare_launch(
        &mut self,
        process: ProcHandle,
        thread: Handle,
        image: &LoadedImage,
        argument: u64,
    ) -> Result<(), ProcessError> {
        self.table.prepare_launch(process, thread, image, argument)
    }

    pub fn launch_info(&self, thread: Handle) -> Option<Launch> {
        self.table.launch_info(thread)
    }
    pub fn switch_context_for(&self, thread: Handle) -> Option<SwitchContext> {
        self.table.switch_context_for(thread)
    }
    pub fn save_tls(&mut self, thread: Handle, tls: TlsContext) -> Result<(), ProcessError> {
        self.table.save_tls(thread, tls)
    }

    pub fn exit<E: ProcessEnv>(
        &mut self, env: &mut E, process: ProcHandle, status: ExitStatus,
    ) -> Result<(), ProcessError> {
        self.table.exit(env, process, status)
    }
    pub fn thread_exited<E: ProcessEnv>(
        &mut self, env: &mut E, process: ProcHandle, thread: Handle, status: i32,
    ) -> Result<(), ProcessError> {
        self.table.thread_exited(env, process, thread, status)
    }
    pub fn fault_exit<E: ProcessEnv>(
        &mut self, env: &mut E, process: ProcHandle, reason: u32,
    ) -> Result<(), ProcessError> {
        self.table.fault_exit(env, process, reason)
    }
    /// Reclaims dead threads/TLS and the inactive address space through D5.
    pub fn collect<E: ProcessEnv>(
        &mut self, env: &mut E, process: ProcHandle,
    ) -> Result<(), ProcessError> {
        self.table.collect(env, process)
    }

    /// Binds the authoritative, monotonic D5 PID to a D6 process owner.
    pub fn register_ipc_owner(
        &self, ipc: &mut K3IpcRuntime, process: ProcHandle,
    ) -> Result<Owner, K3ProcessIpcError> {
        let pid = self.table.pid(process).map_err(K3ProcessIpcError::Process)?;
        ipc.register_process(pid).map_err(K3ProcessIpcError::Ipc)
    }

    pub fn table(&self) -> &ProcessTable<P> { &self.table }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_starts_without_process_or_root() {
        let manager = K3ProcessManager::<4>::new();
        assert_eq!(manager.live(), 0);
        assert_eq!(manager.root(), None);
    }
}
