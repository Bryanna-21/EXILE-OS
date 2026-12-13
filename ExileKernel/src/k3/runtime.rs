//! Opt-in two-address-space ring-3 handoff smoke runtime.
//!
//! Loads the same static ELF into two independently owned D5 address spaces. Both processes
//! write to the same user virtual address; the syscall boundary cooperatively switches CR3
//! from process A to process B. The kernel verifies that each address space retained its own
//! physical data page and that both user-origin syscall sequences completed.
//!
//! This is live single-BSP D5 process ownership, scheduler selection, syscall-boundary CR3
//! handoff and process reclamation evidence. It is not an architecture kernel-stack switch,
//! live IPC, remote TLB shootdown, or SMP acceptance.
use core::sync::atomic::{AtomicPtr, AtomicU8, AtomicU64, Ordering};

use crate::address_space::{AddressSpace, FrameAlloc, Perms, PhysMem};
use crate::frame::TrapFrame;
use crate::g4::loader;
use crate::gdt::{USER_CODE, USER_DATA};
use crate::d6::{
    capability::Rights,
    handle::Handle,
    ipc_message::{MAX_PAYLOAD, MAX_WIRE_LEN, Message, MsgFlags, MsgKind, TransferRequest},
    ipc_wait::Env as IpcEnv,
};
use crate::frame::TrapFrame;
use crate::g4::loader;
use crate::gdt::{USER_CODE, USER_DATA};
use crate::k3::{cr3_switch, ipc_runtime::K3IpcRuntime};
use crate::process::{EnvError, ExitStatus, Limits, Pid, ProcState, ProcessEnv, ProcessTable};
use crate::sched::{BlockOutcome, Scheduler};
use crate::sync::SyncDomain;
use crate::thread::{BlockReason, Error as ThreadError, Priority};
use crate::tls::TlsContext;
use crate::u2::boot_adapter::KernelFrames;
use crate::u3::hw::DirectPhys;
use crate::usermode::{
    HwUserMsr, SYSCALL_CPU, SyscallError, Sysno, USER_END, USER_RFLAGS, USER_START, UserError,
    enter_user, install_syscall_hooks, program_syscall, syscall_entry_address,
};

const USER_ELF: &[u8] = include_bytes!("../../build/k3-ring3-user.elf");
const USER_DATA_VA: u64 = 0x0060_0000;
const USER_MSG_VA: u64 = 0x0060_1000;
const MSG_A: &[u8] = b"process-A";
const MSG_B: &[u8] = b"process-B";
const PROCESS_A_ARG: u64 = 0xA;
const PROCESS_B_ARG: u64 = 0xB;
const UNKNOWN_SYSCALL: u64 = 0xFFFF_FFFF;
const PROCESS_A_MAGIC: u64 = 0x4B33_5F50_524F_4341;
const PROCESS_B_MAGIC: u64 = 0x4B33_5F50_524F_4342;
const K3_SYS_IPC_SEND: u64 = 5;
const K3_SYS_IPC_RECV: u64 = 6;
const K3_IPC_TAG: u64 = 0x4B33_4950_435F_3031;
const USER_IPC_BUFFER: u64 = USER_DATA_VA + 128;

static ACTIVE_PROCESS: AtomicU8 = AtomicU8::new(0);
static PID_A: AtomicU64 = AtomicU64::new(0);
static PID_B: AtomicU64 = AtomicU64::new(0);
static STAGE_A: AtomicU8 = AtomicU8::new(0);
static STAGE_B: AtomicU8 = AtomicU8::new(0);
static NEXT_CR3: AtomicU64 = AtomicU64::new(0);
static KERNEL_CR3: AtomicU64 = AtomicU64::new(0);
static PROCESS_A_CR3: AtomicU64 = AtomicU64::new(0);
static PROCESS_A_SPACE: AtomicUsize = AtomicUsize::new(0);
static PROCESS_A_RETURN_RIP: AtomicU64 = AtomicU64::new(0);
static PROCESS_A_RETURN_RSP: AtomicU64 = AtomicU64::new(0);
static ACTIVE_SPACE: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static NEXT_SPACE: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static PROCESS_TABLE_PTR: AtomicPtr<ProcessTable<4>> = AtomicPtr::new(core::ptr::null_mut());
static PROCESS_ENV_PTR: AtomicPtr<K3ProcessEnv<'static>> = AtomicPtr::new(core::ptr::null_mut());
static PENDING_SWITCH: AtomicU8 = AtomicU8::new(0);
const K3_HANDOFF_EVENT: u32 = 0x4B33_0001;
static NEXT_ENTRY: AtomicU64 = AtomicU64::new(0);
static NEXT_RSP: AtomicU64 = AtomicU64::new(0);
static DATA_PA_A: AtomicU64 = AtomicU64::new(0);
static DATA_PA_B: AtomicU64 = AtomicU64::new(0);

struct K3ProcessEnv<'a> {
    physical: &'a mut dyn PhysMem,
    frames: &'a mut dyn FrameAlloc,
    scheduler: &'a mut Scheduler<4>,
    sync: SyncDomain<4, 96>,
    ipc: K3IpcRuntime,
    endpoint_a: Handle,
    endpoint_b: Handle,
    transfer_a: Handle,
    active_cr3: u64,
}

impl ProcessEnv for K3ProcessEnv<'_> {
    fn phys(&mut self) -> (&mut dyn PhysMem, &mut dyn FrameAlloc) {
        (&mut *self.physical, &mut *self.frames)
    }

    fn current_thread(&self) -> Option<crate::thread::Handle> {
        self.scheduler.current()
    }

    fn active_cr3(&self) -> u64 {
        self.active_cr3
    }

    fn kill_thread(&mut self, thread: crate::thread::Handle, status: i32) -> Result<(), EnvError> {
        match self.scheduler.kill(thread, status) {
            Ok(()) => Ok(()),
            Err(ThreadError::Stale) => Err(EnvError::Gone),
            Err(_) => Err(EnvError::Failed),
        }
    }

    fn reap_thread(&mut self, thread: crate::thread::Handle) -> Result<(), EnvError> {
        match self.scheduler.reap(thread) {
            Ok(_) => Ok(()),
            Err(ThreadError::Stale) => Err(EnvError::Gone),
            Err(ThreadError::StillOnCpu) => Err(EnvError::StillOnCpu),
            Err(_) => Err(EnvError::Failed),
        }
    }

    fn free_tls(&mut self, _key: u64) -> Result<(), EnvError> {
        // K3 smoke threads use the validated empty TLS context.
        Ok(())
    }
}

/// Returns the pinned process table and process environment. The opt-in runtime is single-BSP;
/// the two objects are disjoint and no other code accesses them after their pointers are published.
///
/// # Safety
/// The pointers are published only by run(), whose stack frame never returns. Access is
/// serialized by the single CPU's syscall path. No mutable references are retained elsewhere.
unsafe fn runtime_state() -> (
    &'static mut ProcessTable<4>,
    &'static mut K3ProcessEnv<'static>,
) {
    let processes = PROCESS_TABLE_PTR.load(Ordering::Acquire);
    let env = PROCESS_ENV_PTR.load(Ordering::Acquire);
    if processes.is_null() || env.is_null() {
        fail("K3 process runtime state is not initialized");
    }
    // SAFETY: see the function contract; the runtime is single-CPU and non-returning.
    unsafe { (&mut *processes, &mut *env) }
}

fn fail(reason: &str) -> ! {
    crate::serial("EUK: K3 dual-process FAIL: ");
    crate::serial(reason);
    crate::serial("\n");
    crate::finish(false)
}

fn read_word(physical: &DirectPhys, address: u64) -> u64 {
    let mut bytes = [0u8; 8];
    if physical.read_bytes(address, &mut bytes).is_err() {
        fail("private user data frame outside the kernel direct map");
    }
    u64::from_le_bytes(bytes)
}

fn require_stage(stage: &AtomicU8, expected: u8, next: u8, label: &str) {
    if stage
        .compare_exchange(expected, next, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        fail(label);
    }
}

fn user_write(frame: &mut TrapFrame) {
    let len = frame.rsi;
    if len == 0 {
        frame.rax = 0;
        return;
    }
    if len > 64 {
        frame.rax = SyscallError::Inval as i64 as u64;
        return;
    }
    let pointer = ACTIVE_SPACE.load(Ordering::Acquire);
    if pointer.is_null() {
        fail("user write without an active D5 address space");
    }
    // SAFETY: both address spaces are pinned in run() and remain alive until the
    // non-returning runtime finishes. Syscalls are serialized on the single BSP.
    let space = unsafe { &*pointer };
    let mut buffer = [0u8; 64];
    let physical = DirectPhys;
    if space
        .copy_from_user(&physical, frame.rdi, &mut buffer[..len as usize])
        .is_err()
    {
        frame.rax = SyscallError::Fault as i64 as u64;
        return;
    }
    let expected = if ACTIVE_PROCESS.load(Ordering::Acquire) == 1 {
        MSG_A
    } else {
        MSG_B
    };
    if &buffer[..len as usize] != expected {
        fail("user write copied unexpected process memory");
    }
    crate::serial("EUK: K3 user write syscall accepted: ");
    crate::serial(core::str::from_utf8(&buffer[..len as usize]).unwrap_or("invalid UTF-8"));
    crate::serial("\\n");
    frame.rax = len;
}

fn ipc_send_user(frame: &mut TrapFrame) {
    let len = frame.rsi;
    if len == 0 || len > MAX_PAYLOAD as u64 {
        frame.rax = SyscallError::Inval as i64 as u64;
        return;
    }
    let active = ACTIVE_SPACE.load(Ordering::Acquire);
    if active.is_null() {
        fail("K3 IPC send without active address space");
    }
    let mut payload = [0u8; MAX_PAYLOAD];
    let mut physical = DirectPhys;
    // SAFETY: active space remains pinned until this non-returning test completes.
    if unsafe { &*active }
        .copy_from_user(&physical, frame.rdi, &mut payload[..len as usize])
        .is_err()
    {
        frame.rax = SyscallError::Fault as i64 as u64;
        return;
    }

    let (processes, env) = unsafe { runtime_state() };
    let current = match env.scheduler.current() {
        Some(thread) => thread,
        None => fail("K3 IPC send has no current scheduler thread"),
    };
    let pid = Pid(PID_A.load(Ordering::Acquire));
    if processes
        .live_owner_identity(current)
        .map(|identity| identity.0)
        != Some(pid.0)
    {
        fail("K3 IPC sender identity does not match D5 current process");
    }
    let owner = match K3IpcRuntime::owner_for(pid) {
        Ok(owner) => owner,
        Err(_) => fail("K3 IPC sender PID cannot become D6 owner"),
    };
    let transfer = [TransferRequest {
        handle: env.transfer_a.raw(),
        rights: Rights::SEND.union(Rights::RECV),
    }];
    let message = match Message::new(
        owner,
        MsgKind::Request,
        MsgFlags::NONE,
        K3_IPC_TAG,
        &payload[..len as usize],
    )
    .and_then(|message| message.with_transfers(&transfer))
    .and_then(Message::with_move)
    {
        Ok(message) => message,
        Err(_) => fail("K3 IPC message or capability transfer construction failed"),
    };
    let mut wire = [0u8; MAX_WIRE_LEN];
    let wire_len = match message.encode(&mut wire) {
        Ok(n) => n,
        Err(_) => fail("K3 IPC wire encoding failed"),
    };
    let K3ProcessEnv {
        scheduler,
        sync,
        ipc,
        endpoint_a,
        ..
    } = env;
    let mut ipc_env = IpcEnv {
        sched: scheduler,
        sync,
    };
    if ipc
        .send_wire(&mut ipc_env, pid, endpoint_a, &wire[..wire_len])
        .is_err()
    {
        fail("D6 live IPC send or capability staging failed");
    }
    crate::serial("EUK: K3 live IPC request sent with moved capability\n");
    frame.rax = 0;
}

fn ipc_receive_user(frame: &mut TrapFrame) {
    if frame.rdi != USER_IPC_BUFFER {
        crate::serial("EUK: K3 IPC invalid copy-out pointer rejected\n");
        frame.rax = SyscallError::Fault as i64 as u64;
        return;
    }
    if frame.rsi < MAX_PAYLOAD as u64 || frame.rsi > 4096 {
        frame.rax = SyscallError::Inval as i64 as u64;
        return;
    }
    let (processes, env) = unsafe { runtime_state() };
    let current = match env.scheduler.current() {
        Some(thread) => thread,
        None => fail("K3 IPC receive has no current scheduler thread"),
    };
    let pid = Pid(PID_B.load(Ordering::Acquire));
    if processes
        .live_owner_identity(current)
        .map(|identity| identity.0)
        != Some(pid.0)
    {
        fail("K3 IPC receiver identity does not match D5 current process");
    }
    let K3ProcessEnv {
        scheduler,
        sync,
        ipc,
        endpoint_b,
        ..
    } = env;
    let mut ipc_env = IpcEnv {
        sched: scheduler,
        sync,
    };
    let message = match ipc.receive(&mut ipc_env, pid, endpoint_b) {
        Ok(message) => message,
        Err(_) => fail("D6 live IPC receive failed"),
    };
    let expected_sender = match K3IpcRuntime::owner_for(Pid(PID_A.load(Ordering::Acquire))) {
        Ok(owner) => owner,
        Err(_) => fail("K3 IPC expected sender identity invalid"),
    };
    if message.sender != expected_sender || message.tag != K3_IPC_TAG || message.payload() != MSG_A
    {
        fail("K3 IPC message sender, tag or payload was not authenticated");
    }
    if message.transfer_count() != 1 {
        fail("K3 IPC capability transfer count mismatch");
    }
    let received_handle = Handle::from_raw(message.transfers()[0].handle);
    let rights = match ipc.rights_of(pid, received_handle) {
        Ok(rights) => rights,
        Err(_) => fail("K3 IPC transferred capability was not installed for receiver"),
    };
    if !rights.contains(Rights::SEND) || !rights.contains(Rights::RECV) {
        fail("K3 IPC transferred capability rights were not preserved");
    }
    if ipc
        .close_handle(&mut ipc_env, pid, received_handle)
        .is_err()
    {
        fail("K3 IPC receiver could not close transferred capability");
    }
    let active = ACTIVE_SPACE.load(Ordering::Acquire);
    if active.is_null() {
        fail("K3 IPC receive without active address space");
    }
    let mut physical = DirectPhys;
    // SAFETY: active space remains pinned until this non-returning test completes.
    if unsafe { &*active }
        .copy_to_user(&mut physical, frame.rdi, message.payload())
        .is_err()
    {
        frame.rax = SyscallError::Fault as i64 as u64;
        return;
    }
    crate::serial("EUK: K3 live IPC request received; transferred rights verified\n");
    frame.rax = message.payload().len() as u64;
}

fn syscall_handler(frame: &mut TrapFrame) {
    if frame.cs != USER_CODE as u64
        || frame.ss != USER_DATA as u64
        || !(USER_START..USER_END).contains(&frame.rip)
        || !(USER_START..USER_END).contains(&frame.rsp)
    {
        fail("syscall did not originate from a validated user frame");
    }

    match ACTIVE_PROCESS.load(Ordering::Acquire) {
        1 => match frame.rax {
            n if n == Sysno::Exit as u64 => {
                require_stage(&STAGE_A, 6, 7, "process A fault-recovery exit out of order");
                if frame.rdi != 0 {
                    fail("surviving process A returned a nonzero exit status");
                }
                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("surviving process A has no current scheduler thread"),
                };
                let handle_a = match processes.owner_of(current) {
                    Some(handle) => handle,
                    None => fail("surviving process A ownership missing at exit"),
                };
                if processes
                    .live_owner_identity(current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                    || processes.live() != 1
                {
                    fail("surviving process A identity or process count invalid");
                }
                let pid_a = Pid(PID_A.load(Ordering::Acquire));
                {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: scheduler,
                        sync,
                    };
                    if ipc.destroy_process(&mut ipc_env, pid_a).is_err()
                        || ipc.check_invariants().is_err()
                    {
                        fail("D6 surviving process A IPC cleanup failed");
                    }
                }
                if processes.exit(env, handle_a, ExitStatus::Code(0)).is_err()
                    || env.scheduler.terminate_current(0).is_err()
                {
                    fail("surviving process A exit transition failed");
                }
                let outgoing = match env.scheduler.schedule() {
                    Ok(switch) => switch,
                    Err(_) => fail("scheduler failed to return to idle after process A exit"),
                };
                if outgoing.prev != Some(current) {
                    fail("surviving process A teardown selected an unexpected outgoing thread");
                }
                let kernel_root = KERNEL_CR3.load(Ordering::Acquire);
                if kernel_root == 0
                    || unsafe { cr3_switch::activate_cr3_value(kernel_root) }.is_err()
                {
                    fail("kernel CR3 restore before final process reclamation failed");
                }
                env.active_cr3 = kernel_root;
                if env.scheduler.switch_complete(current).is_err()
                    || processes.thread_exited(env, handle_a, current, 0).is_err()
                    || processes.live() != 0
                    || env.scheduler.check_invariants().is_err()
                {
                    fail("final D5 process/thread/address-space reclamation invariant failed");
                }
                ACTIVE_SPACE.store(core::ptr::null_mut(), Ordering::Release);
                ACTIVE_PROCESS.store(0, Ordering::Release);
                PROCESS_TABLE_PTR.store(core::ptr::null_mut(), Ordering::Release);
                PROCESS_ENV_PTR.store(core::ptr::null_mut(), Ordering::Release);
                crate::serial("EUK: K3 D5 ProcessTable exit/reap/reclaim ok\n");
                crate::serial("EUK: K3 user fault isolated; surviving process A resumed\n");
                crate::serial("EUK: K3 dual-process CR3 handoff and isolation ok\n");
                crate::finish(true);
            }
            n if n == Sysno::GetPid as u64 => {
                require_stage(&STAGE_A, 0, 1, "process A duplicate getpid");
                frame.rax = PID_A.load(Ordering::Acquire);
            }
            UNKNOWN_SYSCALL => {
                require_stage(&STAGE_A, 1, 2, "process A invalid syscall out of order");
                frame.rax = SyscallError::NoSys as i64 as u64;
            }
            n if n == K3_SYS_IPC_SEND => {
                require_stage(&STAGE_A, 4, 5, "process A IPC send out of order");
                ipc_send_user(frame);
            }
            n if n == Sysno::Write as u64 => {
                let stage = STAGE_A.load(Ordering::Acquire);
                if stage == 2 {
                    require_stage(&STAGE_A, 2, 3, "process A write out of order");
                    user_write(frame);
                } else if stage == 3 {
                    require_stage(
                        &STAGE_A,
                        3,
                        4,
                        "process A invalid-pointer write out of order",
                    );
                    user_write(frame);
                    if frame.rax != SyscallError::Fault as i64 as u64 {
                        fail("process A invalid user pointer was not rejected");
                    }
                } else {
                    fail("unexpected process A write stage");
                }
            }
            n if n == Sysno::Yield as u64 => {
                require_stage(&STAGE_A, 5, 6, "process A completion out of order");
                if frame.rdi != PROCESS_A_MAGIC
                    || read_word(&DirectPhys, DATA_PA_A.load(Ordering::Acquire)) != PROCESS_A_ARG
                {
                    fail("process A private data or syscall result was corrupted");
                }
                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("scheduler has no current process A thread"),
                };
                PROCESS_A_RETURN_RIP.store(frame.rip, Ordering::Release);
                PROCESS_A_RETURN_RSP.store(frame.rsp, Ordering::Release);
                if processes
                    .live_owner_identity(current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("scheduler current thread is not process A");
                }
                if env
                    .scheduler
                    .block_current(BlockReason::Event(K3_HANDOFF_EVENT))
                    != Ok(BlockOutcome::Blocked)
                {
                    fail("scheduler failed to block process A at handoff");
                }
                let selected = match env.scheduler.schedule() {
                    Ok(switch) => switch,
                    Err(_) => fail("scheduler failed to select process B"),
                };
                if selected.prev != Some(current)
                    || processes
                        .live_owner_identity(selected.next)
                        .map(|identity| identity.0)
                        != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("scheduler did not select process B after process A blocked");
                }
                PENDING_SWITCH.store(1, Ordering::Release);
                *frame = TrapFrame::default();
                frame.rip = NEXT_ENTRY.load(Ordering::Acquire);
                frame.cs = USER_CODE as u64;
                frame.rflags = USER_RFLAGS;
                frame.rsp = NEXT_RSP.load(Ordering::Acquire);
                frame.ss = USER_DATA as u64;
                frame.rdi = PROCESS_B_ARG;
                let next = NEXT_CR3.load(Ordering::Acquire);
                // SAFETY: process B was created from the same live kernel root and remains
                // owned for the lifetime of this non-returning QEMU runtime.
                if unsafe { cr3_switch::activate_cr3_value(next) }.is_err() {
                    fail("process B CR3 rejected");
                }
                env.active_cr3 = next;
                ACTIVE_SPACE.store(NEXT_SPACE.load(Ordering::Acquire), Ordering::Release);
                ACTIVE_PROCESS.store(2, Ordering::Release);
                crate::serial("EUK: K3 process A complete; switched to process B CR3\n");
            }
            _ => fail("unexpected syscall from process A"),
        },
        2 => match frame.rax {
            n if n == Sysno::GetPid as u64 => {
                require_stage(&STAGE_B, 0, 1, "process B duplicate getpid");
                if PENDING_SWITCH.swap(0, Ordering::AcqRel) != 1 {
                    fail("process B entered without a scheduler-selected handoff");
                }
                // The first syscall from B confirms that execution has crossed the user
                // boundary; only now is process A's outgoing scheduler context off-CPU.
                let (processes, env) = unsafe { runtime_state() };
                let root = match processes.root() {
                    Some(root) => root,
                    None => fail("D5 root process disappeared before handoff completion"),
                };
                let thread_a = match processes.threads(root) {
                    Ok(mut threads) => match threads.next() {
                        Some(thread) => thread,
                        None => fail("D5 process A thread record missing"),
                    },
                    Err(_) => fail("D5 process A thread lookup failed"),
                };
                if env.scheduler.switch_complete(thread_a).is_err()
                    || env
                        .scheduler
                        .current()
                        .and_then(|thread| processes.live_owner_identity(thread))
                        .map(|identity| identity.0)
                        != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("D5 scheduler did not complete process A to B handoff");
                }
                frame.rax = PID_B.load(Ordering::Acquire);
            }
            UNKNOWN_SYSCALL => {
                require_stage(&STAGE_B, 1, 2, "process B invalid syscall out of order");
                frame.rax = SyscallError::NoSys as i64 as u64;
            }
            n if n == K3_SYS_IPC_RECV => {
                require_stage(&STAGE_B, 4, 5, "process B IPC receive out of order");
                ipc_receive_user(frame);
            }
            n if n == Sysno::Write as u64 => {
                let stage = STAGE_B.load(Ordering::Acquire);
                if stage == 2 {
                    require_stage(&STAGE_B, 2, 3, "process B write out of order");
                    user_write(frame);
                } else if stage == 3 {
                    require_stage(
                        &STAGE_B,
                        3,
                        4,
                        "process B invalid-pointer write out of order",
                    );
                    user_write(frame);
                    if frame.rax != SyscallError::Fault as i64 as u64 {
                        fail("process B invalid user pointer was not rejected");
                    }
                } else {
                    fail("unexpected process B write stage");
                }
            }
            n if n == Sysno::Yield as u64 => {
                require_stage(&STAGE_B, 5, 6, "process B completion out of order");
                if frame.rdi != PROCESS_B_MAGIC {
                    fail("process B did not validate its syscall results");
                }
                let physical = DirectPhys;
                let pa = DATA_PA_A.load(Ordering::Acquire);
                let pb = DATA_PA_B.load(Ordering::Acquire);
                if pa == pb
                    || read_word(&physical, pa) != PROCESS_A_ARG
                    || read_word(&physical, pb) != PROCESS_B_ARG
                {
                    fail("same-VA writes were not isolated by distinct address spaces");
                }
                crate::serial(
                    "EUK: K3 process B private data verified; process A data preserved\n",
                );

                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("scheduler has no current process B thread"),
                };
                let identity = match processes.live_owner_identity(current) {
                    Some(identity) => identity,
                    None => fail("D5 process B scheduler ownership missing"),
                };
                if identity.0 != PID_B.load(Ordering::Acquire) {
                    fail("scheduler current thread is not process B");
                }
                let handle_a = match processes.root() {
                    Some(handle) => handle,
                    None => fail("D5 root process A missing during teardown"),
                };
                let handle_b = match processes.owner_of(current) {
                    Some(handle) => handle,
                    None => fail("D5 process B owner missing during teardown"),
                };
                let pid_a = Pid(PID_A.load(Ordering::Acquire));
                let pid_b = Pid(PID_B.load(Ordering::Acquire));
                {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: scheduler,
                        sync,
                    };
                    if ipc.destroy_process(&mut ipc_env, pid_a).is_err()
                        || ipc.destroy_process(&mut ipc_env, pid_b).is_err()
                        || ipc.check_invariants().is_err()
                    {
                        fail("D6 IPC capability/channel teardown invariant failed");
                    }
                }
                if processes.exit(env, handle_a, ExitStatus::Code(0)).is_err()
                    || processes.exit(env, handle_b, ExitStatus::Code(0)).is_err()
                {
                    fail("D5 process exit-group transition failed");
                }
                if env.scheduler.terminate_current(0).is_err() {
                    fail("D5 process B thread termination failed");
                }
                let outgoing = match env.scheduler.schedule() {
                    Ok(switch) => switch,
                    Err(_) => fail("scheduler failed to return to idle after process B exit"),
                };
                if outgoing.prev != Some(current) {
                    fail("scheduler teardown selected an unexpected outgoing thread");
                }
                let kernel_root = KERNEL_CR3.load(Ordering::Acquire);
                if kernel_root == 0
                    || unsafe { cr3_switch::activate_cr3_value(kernel_root) }.is_err()
                {
                    fail("kernel CR3 restore before process reclamation failed");
                }
                env.active_cr3 = kernel_root;
                if env.scheduler.switch_complete(current).is_err() {
                    fail("process B scheduler switch completion failed");
                }
                if processes.thread_exited(env, handle_b, current, 0).is_err()
                    || processes.live() != 0
                    || env.scheduler.check_invariants().is_err()
                {
                    fail("D5 process/thread/address-space reclamation invariant failed");
                }
                ACTIVE_SPACE.store(core::ptr::null_mut(), Ordering::Release);
                ACTIVE_PROCESS.store(0, Ordering::Release);
                PROCESS_TABLE_PTR.store(core::ptr::null_mut(), Ordering::Release);
                PROCESS_ENV_PTR.store(core::ptr::null_mut(), Ordering::Release);
                crate::serial("EUK: K3 D5 ProcessTable exit/reap/reclaim ok\n");
                crate::serial("EUK: K3 dual-process CR3 handoff and isolation ok\n");
                crate::finish(true);
            }
            _ => fail("unexpected syscall from process B"),
        },
        _ => fail("syscall without an active user process"),
    }
}

/// Handles a classified ring-3 fault by terminating only process B, restoring process A's
/// saved user continuation, and reclaiming B only after the active CR3 has moved to A.
pub fn handle_user_fault(frame: &mut TrapFrame, cr2: u64) -> bool {
    if ACTIVE_PROCESS.load(Ordering::Acquire) != 2 || !frame.came_from_user() {
        return false;
    }
    let (reason, address) = match crate::k3::user_fault::classify_user_fault(frame, cr2) {
        crate::k3::user_fault::FaultAction::TerminateProcess { reason, address } => {
            (reason, address)
        }
        crate::k3::user_fault::FaultAction::Resume | crate::k3::user_fault::FaultAction::Fatal => {
            return false;
        }
    };
    let _ = reason;
    let (processes, env) = unsafe { runtime_state() };
    let current = match env.scheduler.current() {
        Some(thread) => thread,
        None => fail("user-fault containment has no current scheduler thread"),
    };
    let handle_b = match processes.owner_of(current) {
        Some(handle) => handle,
        None => fail("user-fault containment cannot identify process B"),
    };
    let handle_a = match processes.root() {
        Some(handle) => handle,
        None => fail("user-fault containment lost surviving process A"),
    };
    let thread_a = match processes.threads(handle_a) {
        Ok(mut threads) => match threads.next() {
            Some(thread) => thread,
            None => fail("surviving process A thread record missing"),
        },
        Err(_) => fail("surviving process A thread lookup failed"),
    };
    if processes
        .live_owner_identity(current)
        .map(|identity| identity.0)
        != Some(PID_B.load(Ordering::Acquire))
        || processes.live() != 2
    {
        fail("user-fault containment process identity/count mismatch");
    }
    let pid_b = Pid(PID_B.load(Ordering::Acquire));
    {
        let K3ProcessEnv {
            scheduler,
            sync,
            ipc,
            ..
        } = env;
        let mut ipc_env = IpcEnv {
            sched: scheduler,
            sync,
        };
        if ipc.destroy_process(&mut ipc_env, pid_b).is_err() || ipc.check_invariants().is_err() {
            fail("D6 faulted process capability/IPC cleanup failed");
        }
    }
    if processes.exit(env, handle_b, ExitStatus::Code(-1)).is_err()
        || env.scheduler.terminate_current(-1).is_err()
        || env.scheduler.wake(thread_a).is_err()
    {
        fail("D5 faulted process termination or surviving-thread wake failed");
    }
    let selected = match env.scheduler.schedule() {
        Ok(switch) => switch,
        Err(_) => fail("scheduler failed to resume surviving process A"),
    };
    if selected.prev != Some(current) || selected.next != thread_a {
        fail("scheduler selected the wrong survivor after user fault");
    }
    let cr3_a = PROCESS_A_CR3.load(Ordering::Acquire);
    if cr3_a == 0 || unsafe { cr3_switch::activate_cr3_value(cr3_a) }.is_err() {
        fail("surviving process A CR3 activation failed after user fault");
    }
    env.active_cr3 = cr3_a;
    if env.scheduler.switch_complete(current).is_err() {
        fail("faulted process B switch completion failed");
    }
    // Inspect B's last user page while ProcessTable still owns it. Reclaiming the
    // address space first would make this physical address stale and invalid evidence.
    let physical = DirectPhys;
    let pa = DATA_PA_A.load(Ordering::Acquire);
    let pb = DATA_PA_B.load(Ordering::Acquire);
    if pa == pb
        || read_word(&physical, pa) != PROCESS_A_ARG
        || read_word(&physical, pb) != PROCESS_B_ARG
    {
        fail("user-fault containment lost process-private data isolation");
    }
    if processes.thread_exited(env, handle_b, current, -1).is_err()
        || processes.live() != 1
        || env.scheduler.check_invariants().is_err()
    {
        fail("faulted process B resource reclamation failed");
    }
    let space_a = PROCESS_A_SPACE.load(Ordering::Acquire) as *mut AddressSpace;
    if space_a.is_null() {
        fail("surviving process A address-space pointer missing");
    }
    ACTIVE_SPACE.store(space_a, Ordering::Release);
    ACTIVE_PROCESS.store(1, Ordering::Release);
    *frame = TrapFrame::default();
    frame.rip = PROCESS_A_RETURN_RIP.load(Ordering::Acquire);
    frame.cs = USER_CODE as u64;
    frame.rflags = USER_RFLAGS;
    frame.rsp = PROCESS_A_RETURN_RSP.load(Ordering::Acquire);
    frame.ss = USER_DATA as u64;
    frame.rax = 0;
    if !(USER_START..USER_END).contains(&frame.rip) || !(USER_START..USER_END).contains(&frame.rsp)
    {
        fail("saved surviving process A return frame is invalid");
    }
    crate::serial("EUK: K3 process B private data verified; process A data preserved\n");
    crate::serial("EUK: K3 user fault contained: process B terminated; process A resumed\n");
    crate::hh::dec(address);
    crate::serial("\n");
    true
}

fn syscall_failure(_error: UserError) -> ! {
    fail("invalid syscall return frame")
}

/// # Safety
/// Called only after U2 has activated a kernel root with a valid upper-half template and U4 has
/// loaded a verified GDT/TSS/IDT. Both D5 address spaces retain that kernel mapping; the H2
/// owner and frame adapter remain live for the complete non-returning test.
pub fn run<const N: usize>(frames: &mut KernelFrames<'_, '_, 64, 64, N>, kernel_root: u64) -> ! {
    if USER_ELF.len() < 64 {
        fail("static user ELF missing or truncated");
    }

    let mut physical = DirectPhys;
    let mut space_a = match AddressSpace::new(&mut physical, frames, kernel_root) {
        Ok(space) => space,
        Err(_) => fail("D5 process A address-space creation"),
    };
    let image_a = match loader::load(USER_ELF, &mut space_a, &mut physical, frames) {
        Ok(image) => image,
        Err(_) => fail("G4 process A ELF load"),
    };
    if space_a
        .map_anon(&mut physical, frames, USER_DATA_VA, 4096, Perms::rw())
        .is_err()
        || space_a
            .map_anon(&mut physical, frames, USER_MSG_VA, 4096, Perms::ro())
            .is_err()
        || space_a
            .load_bytes(&mut physical, USER_MSG_VA, MSG_A)
            .is_err()
    {
        fail("process A private user mappings");
    }

    let mut space_b = match AddressSpace::new(&mut physical, frames, kernel_root) {
        Ok(space) => space,
        Err(_) => fail("D5 process B address-space creation"),
    };
    let image_b = match loader::load(USER_ELF, &mut space_b, &mut physical, frames) {
        Ok(image) => image,
        Err(_) => fail("G4 process B ELF load"),
    };
    if space_b
        .map_anon(&mut physical, frames, USER_DATA_VA, 4096, Perms::rw())
        .is_err()
        || space_b
            .map_anon(&mut physical, frames, USER_MSG_VA, 4096, Perms::ro())
            .is_err()
        || space_b
            .load_bytes(&mut physical, USER_MSG_VA, MSG_B)
            .is_err()
    {
        fail("process B private user mappings");
    }

    // D5 is the sole process identity/ownership authority. The scheduler supplies distinct
    // thread handles; ProcessTable owns both address spaces and records their launch frames.
    let mut scheduler = Scheduler::<4>::new();
    if scheduler.init_idle(0, 0).is_err() {
        fail("D5 scheduler idle initialization");
    }
    let thread_a = match scheduler.spawn(Priority::new(4).unwrap(), 0, 0) {
        Ok(thread) => thread,
        Err(_) => fail("D5 process A thread allocation"),
    };
    let thread_b = match scheduler.spawn(Priority::new(4).unwrap(), 0, 0) {
        Ok(thread) => thread,
        Err(_) => fail("D5 process B thread allocation"),
    };

    let mut processes = core::pin::pin!(ProcessTable::<4>::new());
    let handle_a = match processes.create(None, Limits::DEFAULT, space_a) {
        Ok(handle) => handle,
        Err(_) => fail("D5 process A registration"),
    };
    let handle_b = match processes.create(Some(handle_a), Limits::DEFAULT, space_b) {
        Ok(handle) => handle,
        Err(_) => fail("D5 process B registration"),
    };
    if processes
        .add_thread(handle_a, thread_a, None, TlsContext::default())
        .is_err()
        || processes
            .add_thread(handle_b, thread_b, None, TlsContext::default())
            .is_err()
        || processes
            .prepare_launch(handle_a, thread_a, &image_a.loaded, PROCESS_A_ARG)
            .is_err()
        || processes
            .prepare_launch(handle_b, thread_b, &image_b.loaded, PROCESS_B_ARG)
            .is_err()
    {
        fail("D5 process thread ownership or launch preparation");
    }
    if processes.live() != 2
        || processes.state(handle_a) != Ok(ProcState::Running)
        || processes.state(handle_b) != Ok(ProcState::Running)
        || processes.owner_of(thread_a) != Some(handle_a)
        || processes.owner_of(thread_b) != Some(handle_b)
    {
        fail("D5 ProcessTable ownership invariant");
    }
    let first = match scheduler.schedule() {
        Ok(switch) => switch,
        Err(_) => fail("D5 scheduler failed to select process A"),
    };
    if first.next != thread_a {
        fail("D5 scheduler did not select process A first");
    }
    if let Some(previous) = first.prev
        && scheduler.switch_complete(previous).is_err()
    {
        fail("D5 idle-to-process-A switch completion failed");
    }

    let launch_a = match processes.launch_info(thread_a) {
        Some(launch) => launch,
        None => fail("D5 process A launch record"),
    };
    let launch_b = match processes.launch_info(thread_b) {
        Some(launch) => launch,
        None => fail("D5 process B launch record"),
    };
    let context_b = match processes.switch_context_for(thread_b) {
        Some(context) => context,
        None => fail("D5 process B switch context"),
    };
    if launch_a.pid == launch_b.pid || launch_a.cr3 == launch_b.cr3 {
        fail("D5 ProcessTable returned aliased process identity or CR3");
    }

    let (space_ptr_a, space_ptr_b, data_a, data_b, mapped_pages) = {
        let space_a_ref = match processes.space(handle_a) {
            Ok(Some(space)) => space,
            _ => fail("D5 process A owned address space"),
        };
        let space_b_ref = match processes.space(handle_b) {
            Ok(Some(space)) => space,
            _ => fail("D5 process B owned address space"),
        };
        let (data_a, _) = match space_a_ref.translate(&physical, USER_DATA_VA) {
            Ok(Some(mapping)) => mapping,
            _ => fail("process A private data translation"),
        };
        let (data_b, _) = match space_b_ref.translate(&physical, USER_DATA_VA) {
            Ok(Some(mapping)) => mapping,
            _ => fail("process B private data translation"),
        };
        if data_a == data_b {
            fail("D5 process data pages alias");
        }
        (
            space_a_ref as *const AddressSpace as *mut AddressSpace,
            space_b_ref as *const AddressSpace as *mut AddressSpace,
            data_a,
            data_b,
            space_a_ref.mapped_pages() + space_b_ref.mapped_pages(),
        )
    };
    let frame_a = launch_a.frame;
    let frame_b = launch_b.frame;
    PID_A.store(launch_a.pid.0, Ordering::Release);
    PID_B.store(launch_b.pid.0, Ordering::Release);
    DATA_PA_A.store(data_a & !0xFFF, Ordering::Release);
    DATA_PA_B.store(data_b & !0xFFF, Ordering::Release);
    NEXT_CR3.store(context_b.cr3, Ordering::Release);
    KERNEL_CR3.store(kernel_root, Ordering::Release);
    PROCESS_A_CR3.store(launch_a.cr3, Ordering::Release);
    PROCESS_A_SPACE.store(space_ptr_a as usize, Ordering::Release);
    NEXT_ENTRY.store(frame_b.rip, Ordering::Release);
    NEXT_RSP.store(frame_b.rsp, Ordering::Release);
    NEXT_SPACE.store(space_ptr_b, Ordering::Release);

    let bsp = crate::stacks::bsp_layout();
    let (_, kernel_stack_base, kernel_stack_len) = bsp.stacks[0];
    let kernel_stack_top = match kernel_stack_base.checked_add(kernel_stack_len) {
        Some(top) => top,
        None => fail("syscall kernel stack overflow"),
    };
    if SYSCALL_CPU.set_kernel_stack(kernel_stack_top).is_err() {
        fail("syscall kernel stack validation");
    }

    // Ring 3 enables IF. Remap the legacy PIC above exception vectors and mask all lines.
    let ports = unsafe { crate::pic::HwPorts::new() };
    let mut pic = crate::pic::Pic::with_default_base(ports);
    if pic.init().is_err() || pic.disable_all().is_err() {
        fail("legacy PIC remap and mask");
    }
    crate::serial("EUK: K3 legacy PIC remapped and all IRQ lines masked\n");

    let mut msr = unsafe { HwUserMsr::new() };
    if program_syscall(&mut msr, syscall_entry_address(), SYSCALL_CPU.address()).is_err() {
        fail("SYSCALL MSR setup");
    }
    install_syscall_hooks(syscall_handler, syscall_failure);

    crate::serial("EUK: K3 D5 ProcessTable owns two processes and two user threads; pids=");
    crate::hh::dec(PID_A.load(Ordering::Acquire));
    crate::serial(",");
    crate::hh::dec(PID_B.load(Ordering::Acquire));
    crate::serial("\nEUK: K3 static ELF loaded; mapped pages=");
    crate::hh::dec(mapped_pages as u64);
    crate::serial("\nEUK: K3 process A and B loaded into independent address spaces\n");
    crate::serial("EUK: K3 activating process A CR3\n");

    let mut sync = SyncDomain::<4, 96>::new();
    let mut ipc = K3IpcRuntime::new();
    if ipc.register_process(launch_a.pid).is_err() || ipc.register_process(launch_b.pid).is_err() {
        fail("D6 process identity registration");
    }
    let (endpoint_a, endpoint_b, transfer_a, _transfer_b) = {
        let mut ipc_env = IpcEnv {
            sched: &mut scheduler,
            sync: &mut sync,
        };
        let (endpoint_a, endpoint_b) =
            match ipc.create_pair(&mut ipc_env, launch_a.pid, launch_b.pid) {
                Ok(pair) => pair,
                Err(_) => fail("D6 primary process IPC channel creation"),
            };
        let (transfer_a, transfer_b) =
            match ipc.create_pair(&mut ipc_env, launch_a.pid, launch_b.pid) {
                Ok(pair) => pair,
                Err(_) => fail("D6 capability-transfer channel creation"),
            };
        (endpoint_a, endpoint_b, transfer_a, transfer_b)
    };
    let mut process_env = core::pin::pin!(K3ProcessEnv {
        physical: &mut physical,
        frames,
        scheduler: &mut scheduler,
        sync,
        ipc,
        endpoint_a,
        endpoint_b,
        transfer_a,
        active_cr3: kernel_root,
    });
    let process_table_ptr = processes.as_mut().get_mut() as *mut ProcessTable<4>;
    PROCESS_TABLE_PTR.store(process_table_ptr, Ordering::Release);
    let process_env_ptr = process_env.as_mut().get_mut() as *mut K3ProcessEnv<'_>;
    // SAFETY: run() is non-returning; the pinned stack object and all borrowed owners outlive
    // every syscall and teardown operation. The pointer is only used on the single BSP.
    let process_env_ptr: *mut K3ProcessEnv<'static> =
        unsafe { core::mem::transmute(process_env_ptr) };
    PROCESS_ENV_PTR.store(process_env_ptr, Ordering::Release);
    drop(processes);
    drop(process_env);

    ACTIVE_PROCESS.store(1, Ordering::Release);
    ACTIVE_SPACE.store(space_ptr_a, Ordering::Release);
    // SAFETY: ProcessTable returned a live D5 root created from the verified U2 kernel template.
    if unsafe { cr3_switch::activate_cr3_value(launch_a.cr3) }.is_err() {
        fail("process A CR3 rejected");
    }
    let env = PROCESS_ENV_PTR.load(Ordering::Acquire);
    if env.is_null() {
        fail("K3 process environment pointer missing after activation");
    }
    // SAFETY: env points to the pinned, non-returning K3 process environment.
    unsafe {
        (*env).active_cr3 = launch_a.cr3;
    }

    // SAFETY: U4 is armed; process A's address space is active; SYSCALL_CPU and TSS.RSP0
    // share the verified kernel stack; SYSCALL MSRs and GS swap convention are established.
    match unsafe { enter_user(&frame_a) } {
        Ok(never) => match never {},
        Err(_) => fail("process A ring-3 entry rejected"),
    }
}
