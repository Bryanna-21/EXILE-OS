//! K3 IPC facade over the existing B3 lifecycle and D6 transfer/wait machinery.
#[cfg(euk_k3_runtime)]
pub use crate::b3::process_lifecycle;
pub use crate::d6::ipc as capability_ipc;
pub use crate::d6::ipc_endpoint as endpoints;
pub use crate::d6::ipc_message as messages;
pub use crate::d6::ipc_transfer as transfers;
pub use crate::d6::ipc_wait as waits;

use crate::d6::{
    capability::Rights,
    handle::Handle,
    ipc::{Ipc, IpcStats},
    ipc_message::{Message, MsgId},
    ipc_wait::{Context, Env, RecvStatus, SendStatus},
    object::{Error, Owner},
};
use crate::process::Pid;

/// Process-owned D6 IPC state for K3.
///
/// The process table remains the source of process identity. A D5 PID is converted to a D6
/// Owner before any operation; user-supplied message bytes never select the sender identity.
/// The caller must serialize this object using the kernel's established lock order and pass an
/// Env whose scheduler and SyncDomain are already protected by that order.
pub struct K3IpcRuntime {
    ipc: Ipc,
}

impl Default for K3IpcRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl K3IpcRuntime {
    pub const fn new() -> Self {
        Self { ipc: Ipc::new() }
    }

    pub fn owner_for(pid: Pid) -> Result<Owner, Error> {
        Owner::from_pid(pid)
    }

    /// Registers the D5 process in D6 with an initially empty capability table.
    pub fn register_process(&mut self, pid: Pid) -> Result<Owner, Error> {
        let owner = Self::owner_for(pid)?;
        self.ipc.create_process(owner)?;
        Ok(owner)
    }

    pub fn has_process(&self, pid: Pid) -> bool {
        Self::owner_for(pid).is_ok_and(|owner| self.ipc.has_process(owner))
    }

    /// Creates a channel and grants exactly one endpoint handle to each process.
    pub fn create_pair<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        first: Pid,
        second: Pid,
    ) -> Result<(Handle, Handle), Error> {
        self.ipc
            .create_pair_handles(env, Self::owner_for(first)?, Self::owner_for(second)?)
    }

    pub fn send_wire<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        sender: Pid,
        endpoint: Handle,
        bytes: &[u8],
    ) -> Result<MsgId, Error> {
        self.ipc
            .send_wire(env, Self::owner_for(sender)?, endpoint, bytes)
    }

    pub fn receive<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        receiver: Pid,
        endpoint: Handle,
    ) -> Result<Message, Error> {
        self.ipc.recv(env, Self::owner_for(receiver)?, endpoint)
    }

    /// Blocking calls receive the real execution context from the syscall/trap boundary.
    /// D6 rejects interrupt-context and preemption-disabled callers before changing wait state.
    pub fn send_blocking<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        context: Context,
        sender: Pid,
        endpoint: Handle,
        message: Message,
        timeout: Option<u64>,
    ) -> Result<SendStatus, Error> {
        self.ipc.send_blocking(
            env,
            context,
            Self::owner_for(sender)?,
            endpoint,
            message,
            timeout,
        )
    }

    pub fn send_resume<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        context: Context,
        sender: Pid,
        endpoint: Handle,
    ) -> Result<SendStatus, Error> {
        self.ipc
            .send_resume(env, context, Self::owner_for(sender)?, endpoint)
    }

    pub fn receive_blocking<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        context: Context,
        receiver: Pid,
        endpoint: Handle,
        timeout: Option<u64>,
    ) -> Result<RecvStatus, Error> {
        self.ipc
            .recv_blocking(env, context, Self::owner_for(receiver)?, endpoint, timeout)
    }

    pub fn receive_resume<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        context: Context,
        receiver: Pid,
        endpoint: Handle,
    ) -> Result<RecvStatus, Error> {
        self.ipc
            .recv_resume(env, context, Self::owner_for(receiver)?, endpoint)
    }

    pub fn rights_of(&mut self, pid: Pid, handle: Handle) -> Result<Rights, Error> {
        self.ipc.rights_of(Self::owner_for(pid)?, handle)
    }

    pub fn duplicate_handle(
        &mut self,
        pid: Pid,
        handle: Handle,
        rights: Rights,
    ) -> Result<Handle, Error> {
        self.ipc
            .duplicate_handle(Self::owner_for(pid)?, handle, rights)
    }

    pub fn close_handle<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        pid: Pid,
        handle: Handle,
    ) -> Result<(), Error> {
        self.ipc.close_handle(env, Self::owner_for(pid)?, handle)
    }

    /// Process teardown withdraws its waits and revokes its D6-owned objects/capabilities.
    pub fn destroy_process<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        pid: Pid,
    ) -> Result<usize, Error> {
        self.ipc.destroy_process(env, Self::owner_for(pid)?)
    }

    pub fn stats(&self) -> IpcStats {
        self.ipc.stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d5_process_ids_bind_to_distinct_d6_owners() {
        let mut ipc = K3IpcRuntime::new();
        let first = ipc.register_process(Pid(101)).unwrap();
        let second = ipc.register_process(Pid(202)).unwrap();

        assert_eq!(first.raw(), 101);
        assert_eq!(second.raw(), 202);
        assert_ne!(first, second);
        assert!(ipc.has_process(Pid(101)));
        assert!(ipc.has_process(Pid(202)));
    }

    #[test]
    fn duplicate_process_registration_is_rejected() {
        let mut ipc = K3IpcRuntime::new();
        ipc.register_process(Pid(303)).unwrap();
        assert_eq!(ipc.register_process(Pid(303)), Err(Error::ProcessExists));
    }
}
