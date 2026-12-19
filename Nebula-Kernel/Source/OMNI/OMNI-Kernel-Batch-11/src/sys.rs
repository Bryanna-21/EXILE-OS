//! IPC and service-directory syscalls 0x100..=0x10B for the Rust kernel.
//!
//! The legacy constructor wraps Batch 10 `AbiKernel` and passes non-IPC numbers through untouched.
//! `new_canonical` has no Batch 7/10 scheduler authority: canonical callers supply scheduler and
//! user-memory authorities explicitly. In both modes the caller thread and space come from runtime state;
//! unused argument registers must be zero; handles above 32 bits are rejected, not truncated; user
//! structures are copied into kernel memory and decoded field by field; lengths are bounded before use;
//! output buffers are probed before anything irreversible happens; every capability use is checked.
//!
//! Implemented: one-shot cancellation objects (0x104, 0x105), blocking send and receive with
//! cancellation, finite tick deadlines and unbounded waits, channel wake-up and peer-closure wake-up.
//! Descriptor delivery is intentionally atomic: quota failures leave the queued message untouched.
//! Timeouts are scheduler ticks, not nanoseconds.

use crate::caps::{Handle, ObjectType, Rights};
use crate::ipc::{
    ABI_VERSION_WIRE, Desc, IpcScheduler, IpcWaitResult, MAX_DESC, MAX_MSG_BYTES, Mode, State,
    WIRE_HEADER,
};
use crate::service::{MAX_SERVICE_NAME, ServiceDirectory};
use crate::status;

use nebula_scheduler_core::{
    kthread::StackMemory,
    omni::{LegacyThreadMap, SyscallRuntime},
    omni_sleep::OmniSleepResult,
    thread::{BlockReason, State},
};
use omni_kernel7::sched::{SchedError, SpaceId, ThreadId};
use omni_kernel7::sync::SpinLock;
use omni_kernel7::syscall::{EXIT_BAD_FRAME, EXIT_KILLED, Kernel, SyscallFrame, validate_frame};
use omni_kernel7::uaccess::{Access, UserBacking};
use omni10::abi::{AbiKernel, AbiMode, to_omni};

/// Waiter/wakeup adapter for the canonical Nebula scheduler.
///
/// Legacy Batch 11 thread IDs are accepted only when the identity map explicitly
/// binds them to a live canonical handle. No Batch 7 scheduler state is consulted.
pub struct CanonicalIpcScheduler<'a, const N: usize, M: StackMemory> {
    runtime: &'a SyscallRuntime<'static, N, M>,
    identities: *const LegacyThreadMap<N>,
}

impl<'a, const N: usize, M: StackMemory> CanonicalIpcScheduler<'a, N, M> {
    /// # Safety
    /// The identity map must be static and its accesses serialized with mutation.
    /// This adapter never retains a map reference across a context switch.
    pub const unsafe fn new(
        runtime: &'a SyscallRuntime<'static, N, M>,
        identities: *const LegacyThreadMap<N>,
    ) -> Self {
        Self {
            runtime,
            identities,
        }
    }
}

impl<const N: usize, M: StackMemory> IpcScheduler for CanonicalIpcScheduler<'_, N, M> {
    type Ticket = ();
    fn is_live(&self, thread: u32) -> bool {
        // SAFETY: the pointer is validated by the constructor contract; borrow ends here.
        unsafe { self.identities.as_ref() }
            .is_some_and(|map| {
                matches!(
                    self.runtime.lifecycle_legacy(map, thread),
                    Ok(Some((state, _))) if state != State::Terminated
                )
            })
    }

    fn wake(&self, thread: u32) -> bool {
        // SAFETY: this bookkeeping call does not switch contexts.
        unsafe { self.identities.as_ref() }
            .is_some_and(|map| matches!(self.runtime.wake_legacy(map, thread), Ok(Some(_))))
    }

    fn cancel(&self, thread: u32) -> bool {
        // SAFETY: this bookkeeping call does not switch contexts.
        unsafe { self.identities.as_ref() }
            .is_some_and(|map| matches!(self.runtime.cancel_legacy(map, thread), Ok(Some(_))))
    }

    fn now(&self) -> u64 {
        self.runtime.now()
    }

    fn prepare_wait(&self, thread: u32) -> Result<Self::Ticket, ()> {
        // SAFETY: short identity lookup; no switch occurs in this method.
        let map = unsafe { self.identities.as_ref() }.ok_or(())?;
        (self.runtime.current_legacy_id(map) == Some(thread))
            .then_some(())
            .ok_or(())
    }

    fn wait(
        &self,
        thread: u32,
        event: u32,
        _ticket: Self::Ticket,
        deadline: Option<u64>,
    ) -> IpcWaitResult {
        // SAFETY: canonical syscall entry supplies the pinned-slot and interrupt contract.
        let timeout_ticks = deadline.map(|d| d.saturating_sub(self.runtime.now()));
        if timeout_ticks == Some(0) {
            return IpcWaitResult::TimedOut;
        }
        match unsafe {
            self.runtime.block_legacy_translated(
                self.identities,
                thread,
                BlockReason::Event(event),
                timeout_ticks,
            )
        } {
            Ok(Some(OmniSleepResult::Woken)) => IpcWaitResult::Woken,
            Ok(Some(OmniSleepResult::Timeout)) => IpcWaitResult::TimedOut,
            Ok(Some(OmniSleepResult::Cancelled)) => IpcWaitResult::Cancelled,
            _ => IpcWaitResult::Failed,
        }
    }
}

pub const SYS_ENDPOINT_CREATE: u64 = 0x100;
pub const SYS_ENDPOINT_CLOSE: u64 = 0x101;
pub const SYS_SEND: u64 = 0x102;
pub const SYS_RECV: u64 = 0x103;
pub const SYS_CANCEL_CREATE: u64 = 0x104;
pub const SYS_CANCEL_SIGNAL: u64 = 0x105;
pub const SYS_ENDPOINT_STATS: u64 = 0x106;
pub const SYS_HANDLE_RELEASE: u64 = 0x107;
pub const SYS_SERVICE_REGISTER: u64 = 0x108;
pub const SYS_SERVICE_UNREGISTER: u64 = 0x109;
pub const SYS_SERVICE_CONNECT: u64 = 0x10A;
pub const SYS_SERVICE_ACCEPT: u64 = 0x10B;

pub const SEND_ARGS_SIZE: usize = 48;
pub const DESC_SIZE: usize = 16;
pub const RECV_ARGS_SIZE: usize = 48;
pub const RECV_RESULT_SIZE: usize = 88;
pub const STATS_SIZE: usize = 32;
pub const CREATE_OUT_SIZE: usize = 8;
/// Longest accepted wait, in scheduler ticks.
pub const MAX_WAIT_TICKS: u64 = 1 << 20;
pub const WAIT_FOREVER: u64 = u64::MAX;

const SLOT_DELIVERED: u32 = 1;
const SLOT_REVOKED: u32 = 2;

type R<T> = Result<T, i64>;

/// User-memory authority supplied by the active runtime. Implementations must
/// validate every page and permission for the complete range before touching memory;
/// partial copies on validation failure are forbidden.
pub trait IpcUserMemory {
    fn copy_in(&self, space: SpaceId, addr: u64, out: &mut [u8]) -> Result<(), i64>;
    fn copy_out(&self, space: SpaceId, addr: u64, data: &[u8]) -> Result<(), i64>;
    fn probe_write(&self, space: SpaceId, addr: u64, len: u64) -> Result<(), i64>;
}

struct LegacyIpcMemory<'a> {
    kernel: &'a Kernel,
    backing: &'static dyn UserBacking,
}

impl IpcUserMemory for LegacyIpcMemory<'_> {
    fn copy_in(&self, space: SpaceId, addr: u64, out: &mut [u8]) -> Result<(), i64> {
        let spaces = self.kernel.spaces.lock();
        spaces
            .copy_from_user(
                self.backing,
                space,
                self.kernel.sched.loaded_space(),
                addr,
                out,
            )
            .map_err(|error| error.status())
    }

    fn copy_out(&self, space: SpaceId, addr: u64, data: &[u8]) -> Result<(), i64> {
        let spaces = self.kernel.spaces.lock();
        spaces
            .copy_to_user(
                self.backing,
                space,
                self.kernel.sched.loaded_space(),
                addr,
                data,
            )
            .map_err(|error| error.status())
    }

    fn probe_write(&self, space: SpaceId, addr: u64, len: u64) -> Result<(), i64> {
        let spaces = self.kernel.spaces.lock();
        spaces
            .get(space)
            .ok_or(status::FAULT)?
            .check_range(addr, len, Access::Write)
            .map_err(|error| error.status())
    }
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u64le(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}
fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn handle_arg(v: u64) -> R<Handle> {
    if v > u32::MAX as u64 {
        Err(status::INVALID_ARGUMENT)
    } else {
        Ok(Handle(v as u32))
    }
}

fn require_zero(a: &[u64; 6], from: usize) -> R<()> {
    if a[from..].iter().any(|&v| v != 0) {
        Err(status::INVALID_ARGUMENT)
    } else {
        Ok(())
    }
}

/// Header validation in the fixed order of the Batch 2 wire format. Returns (op, kind, request_id, handles).
fn decode_header(b: &[u8]) -> R<(u16, u16, u64, u32)> {
    if b.len() < WIRE_HEADER {
        return Err(status::INVALID_ARGUMENT);
    }
    let size = u32le(b, 0);
    let abi_ver = u16le(b, 4);
    let op = u16le(b, 6);
    let flags = u32le(b, 8);
    let kind = u16le(b, 12);
    let reserved = u16le(b, 14);
    let request_id = u64le(b, 16);
    let payload_len = u32le(b, 24);
    let handle_count = u32le(b, 28);
    if abi_ver != ABI_VERSION_WIRE {
        return Err(status::BAD_VERSION);
    }
    if flags != 0 || reserved != 0 || op == 0 {
        return Err(status::INVALID_ARGUMENT);
    }
    if !(1..=3).contains(&kind) {
        return Err(status::INVALID_ARGUMENT);
    }
    if size as usize != b.len() || b.len() > MAX_MSG_BYTES {
        return Err(status::INVALID_ARGUMENT);
    }
    if payload_len as usize != b.len() - WIRE_HEADER {
        return Err(status::INVALID_ARGUMENT);
    }
    if handle_count as usize > MAX_DESC {
        return Err(status::INVALID_ARGUMENT);
    }
    Ok((op, kind, request_id, handle_count))
}

pub struct IpcKernel<'k> {
    pub abi: Option<AbiKernel<'k>>,
    backing: Option<&'static dyn UserBacking>,
    pub state: SpinLock<State>,
    pub services: SpinLock<ServiceDirectory>,
}

impl<'k> IpcKernel<'k> {
    /// `backing` must be the same object the Batch 7 `Kernel` was built with.
    pub const fn new(kernel: &'k Kernel, backing: &'static dyn UserBacking) -> Self {
        IpcKernel {
            abi: Some(AbiKernel::new(kernel)),
            backing: Some(backing),
            state: SpinLock::new(State::new()),
            services: SpinLock::new(ServiceDirectory::new()),
        }
    }

    /// Construct a canonical-only IPC runtime with no Batch 7 scheduler or ABI kernel.
    /// All syscall dispatch, blocking and user-memory authority must be supplied per call.
    pub const fn new_canonical() -> IpcKernel<'static> {
        IpcKernel {
            abi: None,
            backing: None,
            state: SpinLock::new(State::new()),
            services: SpinLock::new(ServiceDirectory::new()),
        }
    }

    /// Mint the service-directory authority for a trusted service bootstrap.
    /// This is kernel-only; there is deliberately no user syscall for this operation.
    pub fn create_service_authority(&self, space: SpaceId) -> R<Handle> {
        self.state.lock().create_service_authority(space)
    }

    /// Syscall entry. IPC numbers are handled here; everything else goes to the Batch 10 layer.
    pub fn syscall(&self, mode: AbiMode, f: &mut SyscallFrame) {
        let Some(abi) = self.abi.as_ref() else {
            f.rax = status::INVALID_STATE as u64;
            return;
        };
        if !(SYS_ENDPOINT_CREATE..=SYS_SERVICE_ACCEPT).contains(&f.rax) {
            abi.syscall(mode, f);
            return;
        }
        let mut g = to_omni(mode, f);
        self.ipc_entry(&mut g);
        f.rax = g.rax;
        f.r11 = g.r11;
    }

    fn ipc_entry(&self, g: &mut SyscallFrame) {
        let Some(abi) = self.abi.as_ref() else {
            g.rax = status::INVALID_STATE as u64;
            return;
        };
        let Some(backing) = self.backing else {
            g.rax = status::INVALID_STATE as u64;
            return;
        };
        let k = abi.kernel;
        let caller = match k.sched.current() {
            Some(c) => c,
            None => {
                g.rax = status::INVALID_STATE as u64;
                return;
            }
        };
        if !validate_frame(g) {
            k.sched.exit_current(EXIT_BAD_FRAME);
        }
        // A killed thread must not start new work: its space may already have been cleaned up.
        if k.sched.is_killed(caller) {
            k.sched.exit_current(EXIT_KILLED);
        }
        let space = match k.sched.space_of(caller) {
            Some(s) => s,
            None => {
                g.rax = status::INTERNAL as u64;
                return;
            }
        };
        let memory = LegacyIpcMemory {
            kernel: k,
            backing,
        };
        let r = self.dispatch(&k.sched, &memory, caller.raw(), space, g.rax, g.args());
        g.rax = match r {
            Ok(v) => v,
            Err(e) => e,
        } as u64;
        if k.sched.is_killed(caller) {
            k.sched.exit_current(EXIT_KILLED);
        }
    }

    /// Dispatch one IPC syscall using explicitly supplied scheduler and memory authorities.
    /// The canonical SYSCALL binding validates the return frame before reaching this extension.
    /// Returns false only when the number is outside the Batch 11 range.
    pub fn syscall_with_context(
        &self,
        scheduler: &impl IpcScheduler,
        memory: &impl IpcUserMemory,
        caller: u32,
        space: SpaceId,
        frame: &mut SyscallFrame,
    ) -> bool {
        if !(SYS_ENDPOINT_CREATE..=SYS_SERVICE_ACCEPT).contains(&frame.rax) {
            return false;
        }
        frame.rax = match self.dispatch(scheduler, memory, caller, space, frame.rax, frame.args()) {
            Ok(value) => value,
            Err(error) => error,
        } as u64;
        true
    }

    fn dispatch(
        &self,
        scheduler: &impl IpcScheduler,
        memory: &impl IpcUserMemory,
        caller: u32,
        space: SpaceId,
        nr: u64,
        a: [u64; 6],
    ) -> R<i64> {
        match nr {
            SYS_ENDPOINT_CREATE => self.endpoint_create(scheduler, memory, space, &a),
            SYS_ENDPOINT_CLOSE => {
                require_zero(&a, 1)?;
                let h = handle_arg(a[0])?;
                let mut st = self.state.lock();
                let (oi, _) = st.resolve(space, h, ObjectType::Channel, Rights::ADMIN)?;
                st.close(oi, scheduler);
                Ok(0)
            }
            SYS_HANDLE_RELEASE => {
                require_zero(&a, 1)?;
                let h = handle_arg(a[0])?;
                let mut st = self.state.lock();
                st.table_mut(space)
                    .and_then(|t| t.remove(h))
                    .ok_or(status::INVALID_HANDLE)?;
                st.gc(scheduler);
                Ok(0)
            }
            SYS_ENDPOINT_STATS => self.endpoint_stats(memory, space, &a),
            SYS_SEND => {
                require_zero(&a, 2)?;
                self.send(scheduler, memory, caller, space, handle_arg(a[0])?, a[1])
            }
            SYS_RECV => {
                require_zero(&a, 2)?;
                self.recv(scheduler, memory, caller, space, handle_arg(a[0])?, a[1])
            }
            SYS_CANCEL_CREATE => {
                require_zero(&a, 0)?;
                let handle = self.state.lock().create_cancel(space)?;
                Ok(handle.0 as i64)
            }
            SYS_SERVICE_REGISTER => self.service_register(memory, space, &a),
            SYS_SERVICE_UNREGISTER => self.service_unregister(scheduler, memory, space, &a),
            SYS_SERVICE_CONNECT => self.service_connect(memory, space, &a),
            SYS_SERVICE_ACCEPT => self.service_accept(memory, space, &a),
            SYS_CANCEL_SIGNAL => {
                require_zero(&a, 1)?;
                let h = handle_arg(a[0])?;
                let mut st = self.state.lock();
                let (oi, _) = st.resolve(space, h, ObjectType::Cancellation, Rights::SIGNAL)?;
                st.signal_cancel(oi, scheduler);
                Ok(0)
            }
            _ => Err(status::NO_SYS),
        }
    }

    fn copy_service_name(
        &self,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        ptr: u64,
        len: u64,
    ) -> R<([u8; MAX_SERVICE_NAME], usize)> {
        if len == 0 || len > MAX_SERVICE_NAME as u64 {
            return Err(status::INVALID_ARGUMENT);
        }
        let mut name = [0u8; MAX_SERVICE_NAME];
        let n = len as usize;
        memory.copy_in(space, ptr, &mut name[..n])?;
        Ok((name, n))
    }

    fn service_register(
        &self,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        a: &[u64; 6],
    ) -> R<i64> {
        require_zero(a, 4)?;
        let authority = handle_arg(a[0])?;
        let listener = handle_arg(a[1])?;
        let (name, len) = self.copy_service_name(memory, space, a[2], a[3])?;
        let mut services = self.services.lock();
        let mut state = self.state.lock();
        services.register(&mut state, space, authority, listener, &name[..len])?;
        Ok(0)
    }

    fn service_unregister(
        &self,
        scheduler: &impl IpcScheduler,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        a: &[u64; 6],
    ) -> R<i64> {
        require_zero(a, 2)?;
        let (name, len) = self.copy_service_name(memory, space, a[0], a[1])?;
        let mut services = self.services.lock();
        let mut state = self.state.lock();
        services.unregister(&mut state, space, &name[..len], scheduler)?;
        Ok(0)
    }

    fn service_connect(
        &self,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        a: &[u64; 6],
    ) -> R<i64> {
        require_zero(a, 2)?;
        let (name, len) = self.copy_service_name(memory, space, a[0], a[1])?;
        let mut services = self.services.lock();
        let mut state = self.state.lock();
        let handle = services.connect(&mut state, space, &name[..len])?;
        Ok(handle.0 as i64)
    }

    fn service_accept(
        &self,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        a: &[u64; 6],
    ) -> R<i64> {
        require_zero(a, 2)?;
        let (name, len) = self.copy_service_name(memory, space, a[0], a[1])?;
        self.services
            .lock()
            .accept(space, &name[..len])?
            .map(|handle| handle.0 as i64)
            .ok_or(status::WOULD_BLOCK)
    }

    // ---- calls ---------------------------------------------------------------------

    fn endpoint_create(
        &self,
        scheduler: &impl IpcScheduler,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        a: &[u64; 6],
    ) -> R<i64> {
        require_zero(a, 1)?;
        memory.probe_write(space, a[0], CREATE_OUT_SIZE as u64)?;
        let (h0, h1) = self.state.lock().create_pair(space)?;
        let mut out = [0u8; CREATE_OUT_SIZE];
        out[0..4].copy_from_slice(&h0.0.to_le_bytes());
        out[4..8].copy_from_slice(&h1.0.to_le_bytes());
        if memory.copy_out(space, a[0], &out).is_err() {
            // The caller can never learn the handles: take them back.
            let mut st = self.state.lock();
            if let Some(t) = st.table_mut(space) {
                t.remove(h0);
                t.remove(h1);
            }
            st.gc(scheduler);
            return Err(status::FAULT);
        }
        Ok(0)
    }

    fn endpoint_stats(
        &self,
        memory: &impl IpcUserMemory,
        space: SpaceId,
        a: &[u64; 6],
    ) -> R<i64> {
        require_zero(a, 2)?;
        let h = handle_arg(a[0])?;
        memory.probe_write(space, a[1], STATS_SIZE as u64)?;
        let s = {
            let st = self.state.lock();
            let (oi, _) = st.resolve(space, h, ObjectType::Channel, Rights::INSPECT)?;
            st.stats(oi)
        };
        let mut out = [0u8; STATS_SIZE];
        out[0..4].copy_from_slice(&s.queued_messages.to_le_bytes());
        out[4..8].copy_from_slice(&(if s.peer_dead { 2u32 } else { 0 }).to_le_bytes());
        out[8..16].copy_from_slice(&s.queued_bytes.to_le_bytes());
        out[20..24].copy_from_slice(&s.users.to_le_bytes());
        memory.copy_out(space, a[1], &out)?;
        Ok(0)
    }

    fn send(
        &self,
        scheduler: &impl IpcScheduler,
        memory: &impl IpcUserMemory,
        caller: u32,
        space: SpaceId,
        ep: Handle,
        args_ptr: u64,
    ) -> R<i64> {
        let mut ab = [0u8; SEND_ARGS_SIZE];
        memory.copy_in(space, args_ptr, &mut ab)?;
        let msg_ptr = u64le(&ab, 0);
        let msg_len = u32le(&ab, 8) as usize;
        let desc_count = u32le(&ab, 12) as usize;
        let desc_ptr = u64le(&ab, 16);
        let timeout = u64le(&ab, 24);
        let cancel = u32le(&ab, 32);
        let flags = u32le(&ab, 36);
        let reserved = u64le(&ab, 40);
        if flags != 0 || reserved != 0 {
            return Err(status::INVALID_ARGUMENT);
        }
        if !(WIRE_HEADER..=MAX_MSG_BYTES).contains(&msg_len) || desc_count > MAX_DESC {
            return Err(status::INVALID_ARGUMENT);
        }
        if timeout != WAIT_FOREVER && timeout != 0 && timeout > MAX_WAIT_TICKS {
            return Err(status::INVALID_ARGUMENT);
        }
        let cancel_handle = (cancel != 0).then_some(Handle(cancel));
        let mut buf = [0u8; MAX_MSG_BYTES];
        memory.copy_in(space, msg_ptr, &mut buf[..msg_len])?;
        let (op, kind, request_id, handle_count) = decode_header(&buf[..msg_len])?;
        if handle_count as usize != desc_count {
            return Err(status::INVALID_ARGUMENT);
        }
        let mut descs = [Desc {
            handle: Handle::INVALID,
            otype: ObjectType::Channel,
            mode: Mode::Move,
            rights: Rights::NONE,
        }; MAX_DESC];
        if desc_count > 0 {
            let mut raw = [0u8; MAX_DESC * DESC_SIZE];
            memory.copy_in(space, desc_ptr, &mut raw[..desc_count * DESC_SIZE])?;
            for (i, d) in descs.iter_mut().take(desc_count).enumerate() {
                let o = i * DESC_SIZE;
                let otype = ObjectType::from_raw(raw[o + 4]).ok_or(status::INVALID_ARGUMENT)?;
                let mode = match raw[o + 5] {
                    1 => Mode::Move,
                    2 => Mode::Copy,
                    _ => return Err(status::INVALID_ARGUMENT),
                };
                if u16le(&raw, o + 6) != 0 || u32le(&raw, o + 12) != 0 {
                    return Err(status::INVALID_ARGUMENT);
                }
                let rights =
                    Rights::from_raw(u32le(&raw, o + 8)).ok_or(status::INVALID_ARGUMENT)?;
                *d = Desc {
                    handle: Handle(u32le(&raw, o)),
                    otype,
                    mode,
                    rights,
                };
            }
        }
        let descs = &descs[..desc_count];
        let deadline = (timeout != 0 && timeout != WAIT_FOREVER)
            .then(|| scheduler.now().saturating_add(timeout));
        let mut expired = false;
        loop {
            let mut st = self.state.lock();
            let (oi, _) = st.resolve(space, ep, ObjectType::Channel, Rights::WRITE)?;
            let dst = st.peer_of(oi).ok_or(status::PEER_DEAD)?;
            let cancel_oi = if let Some(h) = cancel_handle {
                Some(
                    st.resolve(space, h, ObjectType::Cancellation, Rights::WAIT)?
                        .0,
                )
            } else {
                None
            };
            if cancel_oi.is_some_and(|ci| st.is_cancelled(ci)) {
                return Err(status::CANCELLED);
            }
            st.validate_descs(space, descs, dst)?;
            if st.queue_len(dst) < crate::ipc::QUEUE_DEPTH {
                st.commit_send(space, dst, &buf[..msg_len], op, kind, request_id, descs)?;
                st.wake_one(dst, scheduler);
                return Ok(0);
            }
            if timeout == 0 {
                return Err(status::WOULD_BLOCK);
            }
            if expired {
                return Err(status::TIMED_OUT);
            }
            // Queue inspection, ticket snapshot and registration are atomic under the IPC lock.
            let remaining = deadline.map(|d| d.saturating_sub(scheduler.now()));
            if remaining == Some(0) {
                return Err(status::TIMED_OUT);
            }
            let ticket = scheduler
                .prepare_wait(caller)
                .map_err(|_| status::INVALID_STATE)?;
            if !st.add_send_waiter(dst, caller, scheduler) {
                return Err(status::BUSY);
            }
            if let Some(ci) = cancel_oi
                && !st.add_waiter(ci, caller, scheduler)
            {
                st.remove_send_waiter(dst, caller);
                return Err(status::BUSY);
            }
            drop(st);
            let r = scheduler.wait(caller, dst as u32, ticket, deadline);
            let mut st = self.state.lock();
            st.remove_send_waiter(dst, caller);
            if let Some(ci) = cancel_oi {
                st.remove_waiter(ci, caller);
            }
            drop(st);
            match r {
                IpcWaitResult::TimedOut => expired = true,
                IpcWaitResult::Woken => {}
                IpcWaitResult::Cancelled => return Err(status::CANCELLED),
                IpcWaitResult::Failed => return Err(status::INVALID_STATE),
            }
        }
    }

    fn recv(
        &self,
        scheduler: &impl IpcScheduler,
        memory: &impl IpcUserMemory,
        caller: u32,
        space: SpaceId,
        ep: Handle,
        args_ptr: u64,
    ) -> R<i64> {
        let mut ab = [0u8; RECV_ARGS_SIZE];
        memory.copy_in(space, args_ptr, &mut ab)?;
        let buf_ptr = u64le(&ab, 0);
        let buf_cap = u32le(&ab, 8) as usize;
        let flags = u32le(&ab, 12);
        let result_ptr = u64le(&ab, 16);
        let timeout = u64le(&ab, 24);
        let cancel = u32le(&ab, 32);
        let res32 = u32le(&ab, 36);
        let res64 = u64le(&ab, 40);
        if flags != 0 || res32 != 0 || res64 != 0 {
            return Err(status::INVALID_ARGUMENT);
        }
        // The buffer must hold the largest possible payload: a message is never truncated and never
        // consumed without being deliverable.
        let max_payload = MAX_MSG_BYTES - WIRE_HEADER;
        if buf_cap < max_payload {
            return Err(status::INVALID_ARGUMENT);
        }
        let cancel_handle = if cancel == 0 {
            None
        } else {
            Some(Handle(cancel))
        };
        if timeout != WAIT_FOREVER && timeout != 0 && timeout > MAX_WAIT_TICKS {
            return Err(status::INVALID_ARGUMENT);
        }
        // Probe before consuming anything.
        memory.probe_write(space, buf_ptr, max_payload as u64)?;
        memory.probe_write(space, result_ptr, RECV_RESULT_SIZE as u64)?;
        let deadline = (timeout != 0 && timeout != WAIT_FOREVER)
            .then(|| scheduler.now().saturating_add(timeout));

        let mut expired = false;
        let mut payload = [0u8; MAX_MSG_BYTES];
        let msg = loop {
            let mut st = self.state.lock();
            let (oi, _) = st.resolve(space, ep, ObjectType::Channel, Rights::READ)?;
            let cancel_oi = if let Some(h) = cancel_handle {
                Some(
                    st.resolve(space, h, ObjectType::Cancellation, Rights::WAIT)?
                        .0,
                )
            } else {
                None
            };
            if cancel_oi.is_some_and(|ci| st.is_cancelled(ci)) {
                return Err(status::CANCELLED);
            }
            if let Some(x) = st.take(space, oi, &mut payload)? {
                st.wake_send_one(oi, scheduler);
                break x;
            }
            if st.is_peer_dead(oi) {
                return Err(status::PEER_DEAD);
            }
            if timeout == 0 {
                return Err(status::WOULD_BLOCK);
            }
            if expired {
                return Err(status::TIMED_OUT);
            }
            // The ticket is taken while the state lock is held: a sender cannot enqueue and wake us
            // between the emptiness check and the block.
            let remaining = deadline.map(|d| d.saturating_sub(scheduler.now()));
            if remaining == Some(0) {
                return Err(status::TIMED_OUT);
            }
            let ticket = scheduler.prepare_wait(caller).map_err(|_| status::INVALID_STATE)?;
            if !st.add_waiter(oi, caller, scheduler) {
                return Err(status::BUSY);
            }
            if let Some(ci) = cancel_oi
                && !st.add_waiter(ci, caller, scheduler)
            {
                st.remove_waiter(oi, caller);
                return Err(status::BUSY);
            }
            drop(st);
            let r = scheduler.wait(caller, oi as u32, ticket, deadline);
            let mut st = self.state.lock();
            st.remove_waiter(oi, caller);
            if let Some(ci) = cancel_oi {
                st.remove_waiter(ci, caller);
            }
            drop(st);
            match r {
                IpcWaitResult::TimedOut => expired = true,
                IpcWaitResult::Woken => {}
                IpcWaitResult::Cancelled => return Err(status::CANCELLED),
                IpcWaitResult::Failed => return Err(status::INVALID_STATE),
            }
        };

        let n = msg.ndesc;
        let handles = msg.handles;
        let mut rb = [0u8; RECV_RESULT_SIZE];
        rb[0..4].copy_from_slice(&((msg.len - WIRE_HEADER) as u32).to_le_bytes());
        rb[4..6].copy_from_slice(&msg.op.to_le_bytes());
        rb[6..8].copy_from_slice(&msg.kind.to_le_bytes());
        rb[8..16].copy_from_slice(&msg.request_id.to_le_bytes());
        rb[20..24].copy_from_slice(&(n as u32).to_le_bytes());
        for (i, h) in handles.iter().take(n).enumerate() {
            let st = if *h == Handle::INVALID {
                SLOT_REVOKED
            } else {
                SLOT_DELIVERED
            };
            rb[24 + i * 8..28 + i * 8].copy_from_slice(&st.to_le_bytes());
            rb[28 + i * 8..32 + i * 8].copy_from_slice(&h.0.to_le_bytes());
        }
        let ok = memory
            .copy_out(space, buf_ptr, &payload[WIRE_HEADER..msg.len])
            .is_ok()
            && memory.copy_out(space, result_ptr, &rb).is_ok();
        if !ok {
            // The message was consumed and cannot be returned. Release what was installed so the
            // caller is not left holding authority it can never name.
            let mut st = self.state.lock();
            if let Some(t) = st.table_mut(space) {
                for h in handles.iter().take(n).filter(|h| **h != Handle::INVALID) {
                    t.remove(*h);
                }
            }
            st.gc(scheduler);
            return Err(status::FAULT);
        }
        Ok(0)
    }

    // ---- lifecycle -----------------------------------------------------------------

    /// Release every capability of `space` (idempotent). Must be called when a space is destroyed.
    pub fn cleanup_space(&self, space: SpaceId) {
        if let Some(abi) = self.abi.as_ref() {
            self.cleanup_space_with_scheduler(space, &abi.kernel.sched);
        }
    }

    /// Release a space's IPC capabilities through the selected scheduler authority.
    pub fn cleanup_space_with_scheduler(&self, space: SpaceId, scheduler: &impl IpcScheduler) {
        self.services.lock().owner_exited(space);
        self.state.lock().cleanup_space(space, scheduler);
    }

    /// Kill all threads of `space` and release its capabilities.
    pub fn terminate_space(&self, space: SpaceId) -> Result<usize, SchedError> {
        let abi = self.abi.as_ref().ok_or(SchedError::InvalidState)?;
        let n = abi.kernel.sched.terminate_space(space)?;
        self.cleanup_space(space);
        Ok(n)
    }
}
