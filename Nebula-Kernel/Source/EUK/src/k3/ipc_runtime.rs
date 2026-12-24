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
    ipc_message::{MAX_WIRE_LEN, Message, MsgFlags, MsgId, MsgKind},
    ipc_wait::{Context, Env, RecvStatus, SendStatus},
    object::{Error, Owner},
    service::{
        Access, RestartHandler, RestartPolicy, ServiceId, ServiceInfo, ServiceLimits,
        ServiceManager,
    },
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
    services: Option<ServiceManager>,
}

impl Default for K3IpcRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl K3IpcRuntime {
    pub const fn new() -> Self {
        Self {
            ipc: Ipc::new(),
            services: None,
        }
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

    /// Installs D6's single capability-protected service directory. The directory is not
    /// globally visible; callers receive only the rights explicitly granted below.
    pub fn initialize_service_directory(&mut self) -> Result<(), Error> {
        if self.services.is_some() {
            return Err(Error::BadState);
        }
        self.services = Some(ServiceManager::new(&mut self.ipc)?);
        Ok(())
    }

    pub fn grant_service_directory(&mut self, pid: Pid, rights: Rights) -> Result<Handle, Error> {
        let owner = Self::owner_for(pid)?;
        self.services
            .as_ref()
            .ok_or(Error::BadState)?
            .grant_directory(&mut self.ipc, owner, rights)
    }

    pub fn create_service_listener<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        pid: Pid,
    ) -> Result<Handle, Error> {
        self.ipc.create_listener(env, Self::owner_for(pid)?)
    }

    pub fn register_listener_service(
        &mut self,
        owner: Pid,
        directory: Handle,
        name: &[u8],
        listener: Handle,
        policy: RestartPolicy,
        access: Access,
        limits: ServiceLimits,
    ) -> Result<(ServiceId, Handle), Error> {
        let owner = Self::owner_for(owner)?;
        self.services.as_mut().ok_or(Error::BadState)?.register(
            &mut self.ipc,
            owner,
            directory,
            name,
            listener,
            policy,
            access,
            limits,
        )
    }

    pub fn lookup_service(
        &mut self,
        client: Pid,
        directory: Handle,
        name: &[u8],
    ) -> Result<ServiceInfo, Error> {
        self.services.as_mut().ok_or(Error::BadState)?.lookup(
            &mut self.ipc,
            Self::owner_for(client)?,
            directory,
            name,
        )
    }

    pub fn connect_service<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        client: Pid,
        directory: Handle,
        name: &[u8],
    ) -> Result<Handle, Error> {
        self.services.as_mut().ok_or(Error::BadState)?.connect(
            &mut self.ipc,
            env,
            Self::owner_for(client)?,
            directory,
            name,
        )
    }

    pub fn accept_service<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        server: Pid,
        listener: Handle,
    ) -> Result<(Handle, Owner), Error> {
        self.ipc.accept(env, Self::owner_for(server)?, listener)
    }

    /// Notifies D6 service supervision after a process has been terminated. The manager also
    /// tears down the process's D6 handles and closes peer connections.
    pub fn service_process_exited<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        pid: Pid,
        failed: bool,
        handler: &mut dyn RestartHandler,
    ) -> Result<usize, Error> {
        let owner = Self::owner_for(pid)?;
        match self.services.as_mut() {
            Some(manager) => manager.process_exited(&mut self.ipc, env, owner, failed, handler),
            None => self.ipc.destroy_process(env, owner),
        }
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

    /// Sends a kernel-constructed message through the sender's process-owned endpoint.
    /// The sender identity is derived from the D5 PID, never from user-provided wire bytes.
    pub fn send_message<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        sender: Pid,
        endpoint: Handle,
        tag: u64,
        payload: &[u8],
    ) -> Result<MsgId, Error> {
        let owner = Self::owner_for(sender)?;
        let message = Message::new(owner, MsgKind::Data, MsgFlags::NONE, tag, payload)?;
        let mut wire = [0u8; MAX_WIRE_LEN];
        let len = message.encode(&mut wire)?;
        self.ipc.send_wire(env, owner, endpoint, &wire[..len])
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

    /// Cancels waits on a process-owned endpoint; D6 enforces the caller's CANCEL right.
    pub fn cancel_endpoint<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
        pid: Pid,
        endpoint: Handle,
    ) -> Result<usize, Error> {
        self.ipc
            .cancel_endpoint(env, Self::owner_for(pid)?, endpoint)
    }

    /// Exposes D6 timeout expiry for the kernel timer path. This wrapper does not itself
    /// install a timer hook; callers must use scheduler -> sync -> IPC serialization order.
    pub fn expire_timeouts<const N: usize, const S: usize>(
        &mut self,
        env: &mut Env<'_, N, S>,
    ) -> Result<usize, Error> {
        self.ipc.expire_timeouts(env)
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

    /// Checks D6 object, capability, endpoint, channel and wait-table invariants.
    pub fn check_invariants(&self) -> Result<(), &'static str> {
        self.ipc.check_invariants()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d6::ipc::testutil::Rig;
    use crate::thread::State;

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
    fn process_owned_wire_send_blocks_wakes_resumes_and_teardown_revokes_handles() {
        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let sender = Pid(101);
        let receiver = Pid(202);
        runtime.register_process(sender).unwrap();
        runtime.register_process(receiver).unwrap();

        let (send_handle, recv_handle) = runtime
            .create_pair(&mut rig.env(), sender, receiver)
            .unwrap();
        let waiter = rig.spawn(4);
        rig.run_until(waiter);
        assert_eq!(
            runtime.receive_blocking(&mut rig.env(), Context::THREAD, receiver, recv_handle, None,),
            Ok(RecvStatus::Blocked)
        );
        assert_eq!(rig.sched.thread(waiter).unwrap().state(), State::Blocked);
        rig.run_once();

        runtime
            .send_message(&mut rig.env(), sender, send_handle, 0xCAFE, b"hello-k3")
            .unwrap();
        assert_eq!(rig.sched.thread(waiter).unwrap().state(), State::Ready);
        rig.run_until(waiter);

        let RecvStatus::Message(received) = runtime
            .receive_resume(&mut rig.env(), Context::THREAD, receiver, recv_handle)
            .unwrap()
        else {
            panic!("woken receiver did not complete");
        };
        assert_eq!(received.sender, K3IpcRuntime::owner_for(sender).unwrap());
        assert_eq!(received.tag, 0xCAFE);
        assert_eq!(received.payload(), b"hello-k3");
        runtime.check_invariants().unwrap();
        rig.check();

        let closed = runtime.destroy_process(&mut rig.env(), receiver).unwrap();
        assert!(closed >= 1);
        assert!(!runtime.has_process(receiver));
        assert!(matches!(
            runtime.receive(&mut rig.env(), receiver, recv_handle),
            Err(Error::NoSuchProcess)
        ));
        assert!(matches!(
            runtime.receive(&mut rig.env(), sender, send_handle),
            Err(Error::PeerClosed)
        ));
        runtime.check_invariants().unwrap();
    }

    #[test]
    fn process_owned_cancel_requires_cancel_right_and_wakes_receiver() {
        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let sender = Pid(401);
        let receiver = Pid(402);
        runtime.register_process(sender).unwrap();
        runtime.register_process(receiver).unwrap();
        let (_send_handle, recv_handle) = runtime
            .create_pair(&mut rig.env(), sender, receiver)
            .unwrap();

        let recv_only = runtime
            .duplicate_handle(receiver, recv_handle, Rights::RECV)
            .unwrap();
        let waiter = rig.spawn(4);
        rig.run_until(waiter);
        assert_eq!(
            runtime.receive_blocking(&mut rig.env(), Context::THREAD, receiver, recv_handle, None),
            Ok(RecvStatus::Blocked)
        );
        assert_eq!(rig.sched.thread(waiter).unwrap().state(), State::Blocked);
        rig.run_once();

        assert_eq!(
            runtime.cancel_endpoint(&mut rig.env(), receiver, recv_only),
            Err(Error::RightsDenied),
            "a RECV-only capability must not cancel endpoint waiters"
        );
        assert_eq!(
            runtime.cancel_endpoint(&mut rig.env(), receiver, recv_handle),
            Ok(1)
        );
        assert_eq!(rig.sched.thread(waiter).unwrap().state(), State::Ready);
        rig.run_until(waiter);
        assert_eq!(
            runtime.receive_resume(&mut rig.env(), Context::THREAD, receiver, recv_handle),
            Err(Error::Cancelled)
        );
        assert_eq!(runtime.stats().wakeups, 1);
        runtime.check_invariants().unwrap();
        rig.sync.check_invariants(&rig.sched).unwrap();
    }

    #[test]
    fn process_owned_cancel_capability_can_be_transferred_to_peer() {
        use crate::d6::ipc_message::TransferRequest;

        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let sender = Pid(451);
        let receiver = Pid(452);
        runtime.register_process(sender).unwrap();
        runtime.register_process(receiver).unwrap();
        let (send_handle, recv_handle) = runtime
            .create_pair(&mut rig.env(), sender, receiver)
            .unwrap();

        let waiter = rig.spawn(4);
        rig.run_until(waiter);

        let transferable_cancel = runtime
            .duplicate_handle(
                receiver,
                recv_handle,
                Rights::CANCEL.union(Rights::TRANSFER),
            )
            .unwrap();
        let transfer = [TransferRequest {
            handle: transferable_cancel.raw(),
            rights: Rights::CANCEL,
        }];
        let grant = Message::new(
            K3IpcRuntime::owner_for(receiver).unwrap(),
            MsgKind::Data,
            MsgFlags::NONE,
            0xCA11,
            b"cancel-cap",
        )
        .and_then(|message| message.with_transfers(&transfer))
        .and_then(Message::with_move)
        .unwrap();
        let mut wire = [0u8; MAX_WIRE_LEN];
        let wire_len = grant.encode(&mut wire).unwrap();
        runtime
            .send_wire(&mut rig.env(), receiver, recv_handle, &wire[..wire_len])
            .unwrap();

        let RecvStatus::Message(received) = runtime
            .receive_blocking(&mut rig.env(), Context::THREAD, sender, send_handle, None)
            .unwrap()
        else {
            panic!("peer did not receive the transferred CANCEL capability");
        };
        assert_eq!(received.sender, K3IpcRuntime::owner_for(receiver).unwrap());
        assert_eq!(received.tag, 0xCA11);
        assert_eq!(received.payload(), b"cancel-cap");
        assert_eq!(received.transfer_count(), 1);
        let cancel_handle = Handle::from_raw(received.transfers()[0].handle);
        assert_eq!(runtime.rights_of(sender, cancel_handle), Ok(Rights::CANCEL));

        assert_eq!(
            runtime.receive_blocking(&mut rig.env(), Context::THREAD, receiver, recv_handle, None,),
            Ok(RecvStatus::Blocked)
        );
        assert_eq!(rig.sched.thread(waiter).unwrap().state(), State::Blocked);
        rig.run_once();
        assert_eq!(
            runtime.cancel_endpoint(&mut rig.env(), sender, cancel_handle),
            Ok(1)
        );
        rig.run_until(waiter);
        assert_eq!(
            runtime.receive_resume(&mut rig.env(), Context::THREAD, receiver, recv_handle),
            Err(Error::Cancelled)
        );
        runtime.check_invariants().unwrap();
        rig.check();
    }

    #[test]
    fn process_owned_ipc_timeout_expires_once_and_releases_wait() {
        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let sender = Pid(501);
        let receiver = Pid(502);
        runtime.register_process(sender).unwrap();
        runtime.register_process(receiver).unwrap();
        let (_send_handle, recv_handle) = runtime
            .create_pair(&mut rig.env(), sender, receiver)
            .unwrap();

        let waiter = rig.spawn(4);
        rig.run_until(waiter);
        assert_eq!(
            runtime.receive_blocking(
                &mut rig.env(),
                Context::THREAD,
                receiver,
                recv_handle,
                Some(3),
            ),
            Ok(RecvStatus::Blocked)
        );
        rig.run_once();
        assert_eq!(runtime.expire_timeouts(&mut rig.env()), Ok(0));
        for _ in 0..3 {
            rig.sched.tick();
        }
        assert_eq!(runtime.expire_timeouts(&mut rig.env()), Ok(1));
        assert_eq!(runtime.expire_timeouts(&mut rig.env()), Ok(0));
        rig.run_until(waiter);
        assert_eq!(
            runtime.receive_resume(&mut rig.env(), Context::THREAD, receiver, recv_handle),
            Err(Error::TimedOut)
        );
        assert_eq!(runtime.stats().wakeups, 1);
        runtime.check_invariants().unwrap();
        rig.sync.check_invariants(&rig.sched).unwrap();
    }

    #[test]
    fn duplicate_process_registration_is_rejected() {
        let mut ipc = K3IpcRuntime::new();
        ipc.register_process(Pid(303)).unwrap();
        assert_eq!(ipc.register_process(Pid(303)), Err(Error::ProcessExists));
    }

    #[test]
    fn process_owned_ipc_negative_rights_matrix_rejects_each_operation() {
        use crate::d6::ipc_message::TransferRequest;

        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let process_a = Pid(471);
        let process_b = Pid(472);
        runtime.register_process(process_a).unwrap();
        runtime.register_process(process_b).unwrap();
        let (handle_a, handle_b) = runtime
            .create_pair(&mut rig.env(), process_a, process_b)
            .unwrap();

        let recv_only = runtime
            .duplicate_handle(process_a, handle_a, Rights::RECV)
            .unwrap();
        let send_only = runtime
            .duplicate_handle(process_b, handle_b, Rights::SEND)
            .unwrap();
        let send_only_a = runtime
            .duplicate_handle(process_a, handle_a, Rights::SEND)
            .unwrap();
        let sender = K3IpcRuntime::owner_for(process_a).unwrap();
        let message =
            Message::new(sender, MsgKind::Data, MsgFlags::NONE, 0xCA12, b"rights").unwrap();
        let mut wire = [0u8; MAX_WIRE_LEN];
        let wire_len = message.encode(&mut wire).unwrap();

        assert_eq!(
            runtime
                .send_wire(&mut rig.env(), process_a, recv_only, &wire[..wire_len])
                .unwrap_err(),
            Error::RightsDenied
        );
        assert_eq!(
            runtime
                .receive_blocking(&mut rig.env(), Context::THREAD, process_b, send_only, None,)
                .unwrap_err(),
            Error::RightsDenied
        );
        assert_eq!(
            runtime
                .cancel_endpoint(&mut rig.env(), process_a, recv_only)
                .unwrap_err(),
            Error::RightsDenied
        );

        let transfer = [TransferRequest {
            handle: send_only_a.raw(),
            rights: Rights::SEND,
        }];
        let moved = Message::new(
            sender,
            MsgKind::Data,
            MsgFlags::NONE,
            0xCA13,
            b"transfer-rights",
        )
        .and_then(|message| message.with_transfers(&transfer))
        .and_then(Message::with_move)
        .unwrap();
        let moved_len = moved.encode(&mut wire).unwrap();
        assert_eq!(
            runtime
                .send_wire(&mut rig.env(), process_a, handle_a, &wire[..moved_len])
                .unwrap_err(),
            Error::RightsDenied
        );
        assert_eq!(runtime.rights_of(process_b, send_only), Ok(Rights::SEND));
        assert_eq!(runtime.rights_of(process_a, send_only_a), Ok(Rights::SEND));
        runtime.destroy_process(&mut rig.env(), process_a).unwrap();
        runtime.destroy_process(&mut rig.env(), process_b).unwrap();
        runtime.check_invariants().unwrap();
        rig.check();
    }

    #[test]
    fn process_owned_close_handle_revokes_only_the_closed_capability() {
        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let process_a = Pid(611);
        let process_b = Pid(612);
        runtime.register_process(process_a).unwrap();
        runtime.register_process(process_b).unwrap();
        let (handle_a, _handle_b) = runtime
            .create_pair(&mut rig.env(), process_a, process_b)
            .unwrap();
        let duplicate = runtime
            .duplicate_handle(process_a, handle_a, Rights::CANCEL)
            .unwrap();

        runtime
            .close_handle(&mut rig.env(), process_a, duplicate)
            .unwrap();
        assert!(runtime.rights_of(process_a, duplicate).is_err());
        assert!(runtime.rights_of(process_a, handle_a).is_ok());
        assert!(
            runtime
                .close_handle(&mut rig.env(), process_a, duplicate)
                .is_err()
        );

        runtime.destroy_process(&mut rig.env(), process_a).unwrap();
        runtime.destroy_process(&mut rig.env(), process_b).unwrap();
        runtime.check_invariants().unwrap();
        rig.check();
    }

    #[test]
    fn process_owned_ipc_repeated_teardown_reclaims_all_handles() {
        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();

        for cycle in 0..32u32 {
            let process_a = Pid(5_000 + u64::from(cycle) * 2);
            let process_b = Pid(5_001 + u64::from(cycle) * 2);
            runtime.register_process(process_a).unwrap();
            runtime.register_process(process_b).unwrap();
            let (handle_a, handle_b) = runtime
                .create_pair(&mut rig.env(), process_a, process_b)
                .unwrap();
            let duplicate_a = runtime
                .duplicate_handle(process_a, handle_a, Rights::RECV)
                .unwrap();
            let duplicate_b = runtime
                .duplicate_handle(process_b, handle_b, Rights::CANCEL.union(Rights::TRANSFER))
                .unwrap();

            runtime.destroy_process(&mut rig.env(), process_a).unwrap();
            runtime.destroy_process(&mut rig.env(), process_b).unwrap();

            assert!(runtime.rights_of(process_a, handle_a).is_err());
            assert!(runtime.rights_of(process_a, duplicate_a).is_err());
            assert!(runtime.rights_of(process_b, handle_b).is_err());
            assert!(runtime.rights_of(process_b, duplicate_b).is_err());
            runtime.check_invariants().unwrap();
        }

        rig.check();
    }

    #[test]
    fn service_directory_register_lookup_connect_accept_and_exchange_are_process_owned() {
        use crate::d6::service::{Access, RestartPolicy, ServiceLimits};

        let mut runtime = K3IpcRuntime::new();
        let mut rig = Rig::new();
        let server = Pid(701);
        let client = Pid(702);
        runtime.register_process(server).unwrap();
        runtime.register_process(client).unwrap();

        runtime.initialize_service_directory().unwrap();
        let server_directory = runtime
            .grant_service_directory(server, Rights::REGISTER)
            .unwrap();
        let client_directory = runtime
            .grant_service_directory(client, Rights::LOOKUP)
            .unwrap();
        let listener = runtime
            .create_service_listener(&mut rig.env(), server)
            .unwrap();
        let (service, management) = runtime
            .register_listener_service(
                server,
                server_directory,
                b"storage",
                listener,
                RestartPolicy::Never,
                Access::Open,
                ServiceLimits::DEFAULT,
            )
            .unwrap();
        assert!(management.raw() != 0);

        let info = runtime
            .lookup_service(client, client_directory, b"storage")
            .unwrap();
        assert_eq!(info.id, service);
        assert_eq!(info.state, crate::d6::service::ServiceState::Available);
        assert_eq!(info.clients, 0);

        let client_endpoint = runtime
            .connect_service(&mut rig.env(), client, client_directory, b"storage")
            .unwrap();
        let (server_endpoint, peer) = runtime
            .accept_service(&mut rig.env(), server, listener)
            .unwrap();
        assert_eq!(peer, K3IpcRuntime::owner_for(client).unwrap());

        runtime
            .send_message(
                &mut rig.env(),
                client,
                client_endpoint,
                0x5354_4F52,
                b"storage-list",
            )
            .unwrap();
        let request = runtime
            .receive(&mut rig.env(), server, server_endpoint)
            .unwrap();
        assert_eq!(request.sender, K3IpcRuntime::owner_for(client).unwrap());
        assert_eq!(request.tag, 0x5354_4F52);
        assert_eq!(request.payload(), b"storage-list");

        runtime
            .send_message(
                &mut rig.env(),
                server,
                server_endpoint,
                0x5354_4F52,
                b"storage-ready",
            )
            .unwrap();
        let response = runtime
            .receive(&mut rig.env(), client, client_endpoint)
            .unwrap();
        assert_eq!(response.sender, K3IpcRuntime::owner_for(server).unwrap());
        assert_eq!(response.tag, 0x5354_4F52);
        assert_eq!(response.payload(), b"storage-ready");

        runtime.check_invariants().unwrap();
        rig.check();
    }

}
