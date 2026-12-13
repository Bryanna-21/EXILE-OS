//! Opt-in two-process ring-3 D5/D6 integration runtime.
//!
//! Loads one static ELF into two independently owned D5 address spaces. B blocks in a
//! process-owned D6 IPC receive, A sends a validated user payload, and the scheduler wakes B.
//! The runtime resumes B's saved syscall frame, verifies same-VA data isolation, then exits
//! both processes and reclaims their threads and address spaces.
//!
//! This is live single-BSP process ownership, D6 capability transfer, IPC block/wake/resume,
//! process-local user-fault containment, and syscall-boundary CR3 handoff evidence. It is not an
//! architecture kernel-stack switch, remote TLB shootdown, or SMP acceptance.
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicPtr, AtomicU8, AtomicU64, Ordering};

use crate::address_space::{AddressSpace, FrameAlloc, Perms, PhysMem};
use crate::d6::capability::Rights;
use crate::d6::handle::Handle as IpcHandle;
use crate::d6::ipc_message::{
    MAX_PAYLOAD, MAX_WIRE_LEN, Message, MsgFlags, MsgKind, TransferRequest,
};
use crate::d6::ipc_wait::{Context as IpcContext, Env as IpcEnv, RecvStatus};
use crate::dispatch::{self, CpuHooks, Kernel, KernelSlot};
use crate::frame::TrapFrame;
use crate::kstack::{StackPool, GUARD_BYTES};
use crate::kthread::{Config as KThreadConfig, Error as KThreadError, MemError, StackMemory, ThreadParams};
use crate::switch;
use crate::g4::loader;
use crate::gdt::{USER_CODE, USER_DATA};
use crate::k3::cr3_switch;
use crate::k3::ipc_runtime::K3IpcRuntime;
use crate::process::{
    EnvError, ExitStatus, Limits, Pid, ProcHandle, ProcState, ProcessEnv, ProcessTable,
};
use crate::sched::{BlockOutcome, Scheduler, WakeOutcome};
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
const USER_IPC_VA: u64 = 0x0060_2000;
const IPC_TAG: u64 = 0xCAFE;
const MSG_A: &[u8] = b"process-A";
const MSG_B: &[u8] = b"process-B";
const PROCESS_A_ARG: u64 = 0xA;
const PROCESS_B_ARG: u64 = 0xB;
const UNKNOWN_SYSCALL: u64 = 0xFFFF_FFFF;
const PROCESS_A_MAGIC: u64 = 0x4B33_5F50_524F_4341;
const PROCESS_B_MAGIC: u64 = 0x4B33_5F50_524F_4342;

static ACTIVE_PROCESS: AtomicU8 = AtomicU8::new(0);
static PID_A: AtomicU64 = AtomicU64::new(0);
static PID_B: AtomicU64 = AtomicU64::new(0);
static STAGE_A: AtomicU8 = AtomicU8::new(0);
static STAGE_B: AtomicU8 = AtomicU8::new(0);
static NEXT_CR3: AtomicU64 = AtomicU64::new(0);
static PROCESS_A_CR3: AtomicU64 = AtomicU64::new(0);
static KERNEL_CR3: AtomicU64 = AtomicU64::new(0);
static ACTIVE_SPACE: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static NEXT_SPACE: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static PROCESS_A_SPACE: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static PROCESS_TABLE_PTR: AtomicPtr<ProcessTable<4>> = AtomicPtr::new(core::ptr::null_mut());
static PROCESS_ENV_PTR: AtomicPtr<K3ProcessEnv<'static>> = AtomicPtr::new(core::ptr::null_mut());
static PENDING_SWITCH: AtomicU8 = AtomicU8::new(0);
const K3_HANDOFF_EVENT: u32 = 0x4B33_0001;
static DATA_PA_A: AtomicU64 = AtomicU64::new(0);
static DATA_PA_B: AtomicU64 = AtomicU64::new(0);

// The opt-in K3 runtime is BSP-only. These large D6 tables live in static storage rather than
// the 16 KiB boot stack, and all access is serialized by the single-CPU syscall path.
struct StaticCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for StaticCell<T> {}

static K3_IPC_STORAGE: StaticCell<K3IpcRuntime> = StaticCell(UnsafeCell::new(K3IpcRuntime::new()));
static K3_SYNC_STORAGE: StaticCell<SyncDomain<4, 96>> =
    StaticCell(UnsafeCell::new(SyncDomain::new()));

const K3_STACK_SLOTS: usize = 4;
const K3_STACK_BYTES: u64 = 16 * 1024;
const K3_STACK_POOL_BYTES: usize =
    K3_STACK_SLOTS * (K3_STACK_BYTES + GUARD_BYTES) as usize;

#[repr(C, align(4096))]
struct K3StackPoolMem([u8; K3_STACK_POOL_BYTES]);

static mut K3_STACK_POOL: K3StackPoolMem = K3StackPoolMem([0; K3_STACK_POOL_BYTES]);

struct K3StackMem {
    lo: usize,
    hi: usize,
}

impl K3StackMem {
    fn span(&self, addr: u64, len: usize) -> Result<usize, MemError> {
        let a = usize::try_from(addr).map_err(|_| MemError)?;
        let end = a.checked_add(len).ok_or(MemError)?;
        if a < self.lo || end > self.hi {
            return Err(MemError);
        }
        Ok(a)
    }
}

impl StackMemory for K3StackMem {
    fn write(&mut self, addr: u64, data: &[u8]) -> Result<(), MemError> {
        let start = self.span(addr, data.len())?;
        for (offset, byte) in data.iter().enumerate() {
            // SAFETY: span proves the entire write lies inside the owned static pool.
            unsafe { core::ptr::write_volatile((start + offset) as *mut u8, *byte) };
        }
        Ok(())
    }

    fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
        let len = usize::try_from(len).map_err(|_| MemError)?;
        let start = self.span(addr, len)?;
        for offset in 0..len {
            // SAFETY: span proves the entire scrub lies inside the owned static pool.
            unsafe { core::ptr::write_volatile((start + offset) as *mut u8, 0) };
        }
        Ok(())
    }
}

static K3_KERNEL: KernelSlot<4, K3StackMem> = KernelSlot::new();

struct K3Scheduler {
    slot: &'static KernelSlot<4, K3StackMem>,
}

static K3_SCHEDULER: K3Scheduler = K3Scheduler { slot: &K3_KERNEL };
static K3_RESCHED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static K3_EXIT_PENDING: StaticCell<Option<(crate::thread::Handle, ProcHandle, i32)>> =
    StaticCell(UnsafeCell::new(None));

impl K3Scheduler {
    fn with<R>(&self, f: impl FnOnce(&mut Scheduler<4>) -> R) -> R {
        self.slot.with(|kernel| f(kernel.sched_mut()))
    }

    fn create(&self, entry: u64, arg: u64, priority: Priority) -> Result<crate::thread::Handle, KThreadError> {
        self.slot.with(|kernel| kernel.create(ThreadParams { entry, arg, priority }))
    }

    fn create_idle(&self, entry: u64, arg: u64) -> Result<crate::thread::Handle, KThreadError> {
        self.slot.with(|kernel| kernel.create_idle(entry, arg))
    }

    fn current(&self) -> Option<crate::thread::Handle> {
        self.slot.with(|kernel| kernel.sched().current())
    }

    fn check_invariants(&self) -> Result<(), &'static str> {
        self.slot.with(|kernel| kernel.sched().check_invariants())
    }

    fn kill(&self, thread: crate::thread::Handle, status: i32) -> Result<(), ThreadError> {
        self.with(|scheduler| scheduler.kill(thread, status))
    }

    fn reap(&self, thread: crate::thread::Handle) -> Result<i32, KThreadError> {
        self.slot.with(|kernel| kernel.destroy(thread))
    }

    fn wake(&self, thread: crate::thread::Handle) -> Result<WakeOutcome, ThreadError> {
        self.with(|scheduler| scheduler.wake(thread))
    }

    fn block_current(&self, reason: BlockReason) -> Result<BlockOutcome, ThreadError> {
        self.with(|scheduler| scheduler.block_current(reason))
    }

    fn terminate_current(&self, status: i32) -> Result<(), ThreadError> {
        self.with(|scheduler| scheduler.terminate_current(status))
    }
}

fn k3_entry(f: extern "sysv64" fn(u64) -> i32) -> u64 {
    f as *const () as usize as u64
}

fn k3_cpu_id() -> usize { 0 }
fn k3_irq_save() -> bool { crate::smp::preempt::irq_save() }
fn k3_irq_restore(was_enabled: bool) { crate::smp::preempt::irq_restore(was_enabled); }
fn k3_preempt_disable() {
    if crate::smp::preempt::disable().is_err() {
        fail("K3 preemption-disable overflow");
    }
}
fn k3_preempt_enable() {
    match crate::smp::preempt::enable() {
        Ok(true) => K3_RESCHED.store(true, Ordering::Release),
        Ok(false) => {}
        Err(_) => fail("K3 preemption-enable underflow"),
    }
}
unsafe fn k3_fpu_init(area: *mut u8) {
    let mxcsr: u32 = 0x1f80;
    // SAFETY: dispatch owns a 64-byte-aligned, 1024-byte FPU area for this thread.
    unsafe {
        core::arch::asm!(
            "fninit",
            "ldmxcsr [{mxcsr}]",
            "fxsave64 [{area}]",
            mxcsr = in(reg) &mxcsr,
            area = in(reg) area,
            options(nostack, preserves_flags)
        );
    }
}
unsafe fn k3_fpu_switch(previous: *mut u8, next: *const u8) {
    // SAFETY: dispatch calls this with interrupts disabled and stable per-thread FPU areas.
    unsafe {
        core::arch::asm!(
            "fxsave64 [{previous}]",
            "fxrstor64 [{next}]",
            previous = in(reg) previous,
            next = in(reg) next,
            options(nostack, preserves_flags)
        );
    }
}
fn k3_set_resched() { K3_RESCHED.store(true, Ordering::Release); }
fn k3_take_resched() -> bool { K3_RESCHED.swap(false, Ordering::AcqRel) }
fn k3_kick_cpu(_cpu: usize) {}

static K3_CPU_HOOKS: CpuHooks = CpuHooks {
    cpu_id: k3_cpu_id,
    irq_save: k3_irq_save,
    irq_restore: k3_irq_restore,
    preempt_disable: k3_preempt_disable,
    preempt_enable: k3_preempt_enable,
    fpu_init: k3_fpu_init,
    fpu_switch: k3_fpu_switch,
    set_resched: k3_set_resched,
    take_resched: k3_take_resched,
    kick_cpu: k3_kick_cpu,
    switch_thread: k3_switch_thread,
    switch_complete: k3_switch_complete,
};

struct K3ProcessEnv<'a> {
    physical: &'a mut dyn PhysMem,
    frames: &'a mut dyn FrameAlloc,
    scheduler: &'static K3Scheduler,
    sync: &'a mut SyncDomain<4, 96>,
    ipc: &'a mut K3IpcRuntime,
    ipc_handle_a: IpcHandle,
    ipc_handle_b: IpcHandle,
    transfer_handle_a: IpcHandle,
    thread_a: crate::thread::Handle,
    thread_b: crate::thread::Handle,
    frame_a: TrapFrame,
    faulted_handle_b: Option<ProcHandle>,
    active_cr3: u64,
}

impl K3ProcessEnv<'_> {
    fn with_ipc<R>(
        &mut self,
        f: impl FnOnce(&mut K3IpcRuntime, &mut IpcEnv<'_, 4, 96>) -> R,
    ) -> R {
        let scheduler = self.scheduler;
        let sync = &mut *self.sync;
        let ipc = &mut *self.ipc;
        scheduler.with(|sched| {
            let mut ipc_env = IpcEnv { sched, sync };
            f(ipc, &mut ipc_env)
        })
    }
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
            Err(KThreadError::Thread(ThreadError::Stale)) => Err(EnvError::Gone),
            Err(KThreadError::Thread(ThreadError::StillOnCpu)) => Err(EnvError::StillOnCpu),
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

fn k3_switch_thread(thread: crate::thread::Handle, stack_top: u64) {
    let table = PROCESS_TABLE_PTR.load(Ordering::Acquire);
    let env = PROCESS_ENV_PTR.load(Ordering::Acquire);
    if table.is_null() || env.is_null() {
        fail("K3 switch hook ran before process state publication");
    }
    let kernel_root = KERNEL_CR3.load(Ordering::Acquire);
    if kernel_root == 0 {
        fail("K3 switch hook has no kernel root");
    }
    // SAFETY: process table and environment are pinned for the non-returning runtime; the
    // dispatcher calls this on the single BSP with interrupts disabled and no scheduler lock.
    let (cr3, pid, space) = unsafe {
        let table = &*table;
        match table.owner_of(thread) {
            Some(owner) => {
                let launch = match table.launch_info(thread) {
                    Some(launch) => launch,
                    None => fail("K3 incoming process thread has no launch record"),
                };
                let space = match table.space(owner) {
                    Ok(Some(space)) => space as *const AddressSpace as *mut AddressSpace,
                    _ => fail("K3 incoming process has no owned address space"),
                };
                (launch.cr3, launch.pid.0, space)
            }
            None => (kernel_root, 0, core::ptr::null_mut()),
        }
    };
    if cr3 == 0 || unsafe { cr3_switch::activate_cr3_value(cr3) }.is_err() {
        fail("K3 dispatcher could not activate incoming address space");
    }
    if SYSCALL_CPU.set_kernel_stack(stack_top).is_err()
        || crate::stacks::set_bsp_kernel_stack(stack_top).is_err()
    {
        fail("K3 dispatcher could not install incoming per-thread kernel stack");
    }
    // SAFETY: env is the pinned K3 environment and this callback is serialized on the BSP.
    unsafe { (*env).active_cr3 = cr3; }
    ACTIVE_SPACE.store(space, Ordering::Release);
    let active = if pid != 0 && pid == PID_A.load(Ordering::Acquire) {
        1
    } else if pid != 0 && pid == PID_B.load(Ordering::Acquire) {
        2
    } else {
        0
    };
    ACTIVE_PROCESS.store(active, Ordering::Release);
}

fn k3_switch_complete(previous: Option<crate::thread::Handle>) {
    let Some(previous) = previous else { return };
    // Only a thread explicitly marked as exiting may be collected here. The callback runs on
    // the incoming thread's stack, after Scheduler::switch_complete cleared on_cpu for previous.
    let pending = unsafe { &mut *K3_EXIT_PENDING.0.get() };
    let Some((thread, process, status)) = *pending else { return };
    if thread != previous {
        return;
    }
    let (processes, env) = unsafe { runtime_state() };
    if processes.thread_exited(env, process, thread, status).is_err() {
        fail("K3 D5 thread-exit collection failed after architecture context switch");
    }
    *pending = None;
}

extern "sysv64" fn k3_first_run() {
    let previous = match K3_KERNEL.with(|kernel| kernel.complete_switch_prev()) {
        Ok(previous) => previous,
        Err(_) => fail("K3 first-run switch completion failed"),
    };
    k3_switch_complete(previous);
    // A new thread begins with IF=0; the syscall/TSS state and scheduler transition are complete.
    unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
}

extern "sysv64" fn k3_thread_exit(status: i32) -> ! {
    unsafe { dispatch::exit_current(&K3_KERNEL, status) }
}

extern "sysv64" fn k3_process_entry(which: u64) -> i32 {
    let (processes, env) = unsafe { runtime_state() };
    let thread = match which {
        1 => env.thread_a,
        2 => env.thread_b,
        _ => fail("K3 process trampoline received an invalid process selector"),
    };
    let launch = match processes.launch_info(thread) {
        Some(launch) => launch,
        None => fail("K3 process trampoline has no D5 launch frame"),
    };
    match unsafe { enter_user(&launch.frame) } {
        Ok(never) => match never {},
        Err(_) => fail("K3 process ring-3 entry rejected"),
    }
}

extern "sysv64" fn k3_idle(_: u64) -> i32 {
    loop {
        let (processes, env) = unsafe { runtime_state() };
        if processes.live() == 0 {
            if env.scheduler.check_invariants().is_err()
                || K3_KERNEL.with(|kernel| kernel.check_accounting().is_err())
            {
                fail("K3 final scheduler/stack accounting invariant failed");
            }
            ACTIVE_SPACE.store(core::ptr::null_mut(), Ordering::Release);
            ACTIVE_PROCESS.store(0, Ordering::Release);
            PROCESS_TABLE_PTR.store(core::ptr::null_mut(), Ordering::Release);
            PROCESS_ENV_PTR.store(core::ptr::null_mut(), Ordering::Release);
            crate::serial("EUK: K3 per-process kernel stacks switched and reclaimed\n");
            crate::serial("EUK: K3 D5 ProcessTable exit/reap/reclaim ok\n");
            crate::serial("EUK: K3 dual-process CR3 handoff and isolation ok\n");
            crate::finish(true);
        }
        core::hint::spin_loop();
    }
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

fn user_write(frame: &mut TrapFrame, expected: &[u8]) -> i64 {
    let len = frame.rsi;
    if len == 0 {
        return 0;
    }
    if len > 64 {
        return SyscallError::Inval as i64;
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
        return SyscallError::Fault as i64;
    }
    if &buffer[..len as usize] != expected {
        fail("user write copied unexpected process memory");
    }
    crate::serial("EUK: K3 user write syscall accepted: ");
    crate::serial(core::str::from_utf8(&buffer[..len as usize]).unwrap_or("invalid UTF-8"));
    crate::serial("\n");
    len as i64
}

fn syscall_handler(frame: &mut TrapFrame) {
    let active = ACTIVE_PROCESS.load(Ordering::Acquire);
    if active != 1 && active != 2 {
        fail("syscall before K3 runtime activation");
    }
    match active {
        1 => match frame.rax {
            n if n == Sysno::Exit as u64 => {
                require_stage(&STAGE_A, 6, 7, "surviving process A exit out of order");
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
                let faulted_handle_b = match env.faulted_handle_b.take() {
                    Some(handle) => handle,
                    None => fail("surviving process A has no deferred process-B reap record"),
                };
                let thread_b = env.thread_b;
                let reap_result = processes.thread_exited(env, faulted_handle_b, thread_b, -1);
                match reap_result {
                    Ok(()) => {
                        crate::serial("EUK: K3 deferred B thread-exit collection succeeded\n")
                    }
                    Err(crate::process::Error::Env(EnvError::StillOnCpu)) => {
                        fail("deferred B reap still sees process B on CPU");
                    }
                    Err(crate::process::Error::Env(EnvError::Gone)) => {
                        fail("deferred B reap found its scheduler thread already gone");
                    }
                    Err(crate::process::Error::Env(EnvError::Failed)) => {
                        fail("deferred B reap scheduler operation failed");
                    }
                    Err(crate::process::Error::SpaceActive) => {
                        fail("deferred B reap still sees process B address space active");
                    }
                    Err(crate::process::Error::Space(_)) => {
                        fail("deferred B address-space destruction failed");
                    }
                    Err(_) => fail("deferred B process-table thread-exit failed"),
                }
                let (reaped_pid, reaped_status) =
                    match processes.wait_child(handle_a, faulted_handle_b) {
                        Ok(result) => result,
                        Err(_) => fail("surviving process A could not reap zombie process B"),
                    };
                if reaped_pid.0 != PID_B.load(Ordering::Acquire)
                    || reaped_status != ExitStatus::Code(-1)
                {
                    fail("surviving process A reaped the wrong child or exit status");
                }
                if processes.live() != 1 {
                    fail("deferred B reap did not leave exactly process A live");
                }
                if env.scheduler.check_invariants().is_err() {
                    fail("scheduler invariants failed after deferred B reap");
                }
                crate::serial("EUK: K3 process B deferred reap/reclaim completed\n");
                if processes
                    .live_owner_identity(current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("surviving process A identity invalid after process-B reap");
                }
                let pid_a = Pid(PID_A.load(Ordering::Acquire));
                let cleanup = {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: &mut **scheduler,
                        sync: &mut **sync,
                    };
                    (
                        ipc.destroy_process(&mut ipc_env, pid_a),
                        ipc.check_invariants(),
                        sync.live_objects() == 0 && sync.waiting_threads() == 0,
                    )
                };
                if cleanup.0.is_err() || cleanup.1.is_err() || !cleanup.2 {
                    fail("D6 surviving process A IPC cleanup/invariants failed");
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
                require_stage(&STAGE_A, 0, 1, "process A getpid out of order");
                if PENDING_SWITCH.swap(0, Ordering::AcqRel) != 2 {
                    fail("process A entered without completing the B-to-A scheduler handoff");
                }
                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("scheduler has no current process A thread"),
                };
                if env.scheduler.switch_complete(env.thread_b).is_err()
                    || processes
                        .live_owner_identity(current)
                        .map(|identity| identity.0)
                        != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("scheduler failed to complete process B to A handoff");
                }
                frame.rax = PID_A.load(Ordering::Acquire);
            }
            n if n == UNKNOWN_SYSCALL => {
                require_stage(&STAGE_A, 1, 2, "process A unknown syscall out of order");
                frame.rax = SyscallError::NoSys as i64 as u64;
            }
            n if n == Sysno::Write as u64 => {
                let stage = STAGE_A.load(Ordering::Acquire);
                if stage == 2 {
                    require_stage(&STAGE_A, 2, 3, "process A write out of order");
                    let result = user_write(frame, b"process-A");
                    if result != b"process-A".len() as i64 {
                        fail("process A user write length mismatch");
                    }
                    frame.rax = result as u64;
                } else if stage == 3 {
                    require_stage(&STAGE_A, 3, 4, "process A invalid write out of order");
                    let result = user_write(frame, b"process-A");
                    if result != SyscallError::Fault as i64 {
                        fail("process A invalid user pointer was not rejected");
                    }
                    frame.rax = result as u64;
                    crate::serial("EUK: K3 process A invalid user pointer rejected\n");
                } else {
                    fail("process A unexpected write syscall");
                }
            }
            n if n == Sysno::IpcSend as u64 => {
                require_stage(&STAGE_A, 4, 5, "process A IPC send out of order");
                let len = frame.rsi as usize;
                if len == 0 || len > MAX_PAYLOAD || frame.rsi > MAX_PAYLOAD as u64 {
                    fail("process A IPC payload length rejected");
                }
                let space_ptr = ACTIVE_SPACE.load(Ordering::Acquire);
                if space_ptr.is_null() {
                    fail("process A IPC send has no active address space");
                }
                let mut payload = [0u8; MAX_PAYLOAD];
                // SAFETY: ACTIVE_SPACE points to process A's live D5 address space; copy_from_user
                // validates the complete user range and its read permissions.
                if unsafe { &*space_ptr }
                    .copy_from_user(&DirectPhys, frame.rdi, &mut payload[..len])
                    .is_err()
                {
                    fail("process A IPC copy_from_user rejected its message");
                }
                let sender = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("scheduler has no current thread for IPC send"),
                };
                if processes
                    .live_owner_identity(current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("K3 IPC sender does not own the current D5 thread");
                }
                let owner = match K3IpcRuntime::owner_for(sender) {
                    Ok(owner) => owner,
                    Err(_) => fail("K3 IPC sender PID cannot become D6 owner"),
                };
                let transfer = [TransferRequest {
                    handle: env.transfer_handle_a.raw(),
                    rights: Rights::SEND.union(Rights::RECV),
                }];
                let message = match Message::new(
                    owner,
                    MsgKind::Request,
                    MsgFlags::NONE,
                    frame.rdx,
                    &payload[..len],
                )
                .and_then(|message| message.with_transfers(&transfer))
                .and_then(Message::with_move)
                {
                    Ok(message) => message,
                    Err(_) => fail("D6 IPC message or capability transfer construction failed"),
                };
                let mut wire = [0u8; MAX_WIRE_LEN];
                let wire_len = match message.encode(&mut wire) {
                    Ok(len) => len,
                    Err(_) => fail("D6 IPC wire encoding failed"),
                };
                let sent = {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ipc_handle_a,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: &mut **scheduler,
                        sync: &mut **sync,
                    };
                    ipc.send_wire(&mut ipc_env, sender, *ipc_handle_a, &wire[..wire_len])
                };
                if sent.is_err() {
                    fail("process A D6 IPC send/capability staging failed");
                }
                frame.rax = len as u64;
                crate::serial("EUK: K3 live IPC request sent with moved capability\n");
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
                if processes
                    .live_owner_identity(current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("scheduler current thread is not process A");
                }
                env.frame_a = *frame;
                if env
                    .scheduler
                    .block_current(BlockReason::Event(K3_HANDOFF_EVENT))
                    != Ok(BlockOutcome::Blocked)
                {
                    fail("scheduler failed to block process A at handoff");
                }
                let selected = match env.scheduler.schedule() {
                    Ok(switch) => switch,
                    Err(_) => fail("scheduler failed to select process B after IPC wake"),
                };
                if selected.prev != Some(current)
                    || processes
                        .live_owner_identity(selected.next)
                        .map(|identity| identity.0)
                        != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("scheduler did not select the IPC-woken process B");
                }
                let received = {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ipc_handle_b,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: &mut **scheduler,
                        sync: &mut **sync,
                    };
                    ipc.receive_resume(
                        &mut ipc_env,
                        IpcContext::THREAD,
                        Pid(PID_B.load(Ordering::Acquire)),
                        *ipc_handle_b,
                    )
                };
                let message = match received {
                    Ok(RecvStatus::Message(message)) => message,
                    _ => fail("D6 IPC receive_resume did not deliver the pending message"),
                };
                let expected_sender =
                    match K3IpcRuntime::owner_for(Pid(PID_A.load(Ordering::Acquire))) {
                        Ok(owner) => owner,
                        Err(_) => fail("K3 IPC process A owner lookup failed"),
                    };
                if message.sender != expected_sender
                    || message.tag != IPC_TAG
                    || message.payload() != b"process-A"
                {
                    fail("D6 IPC sender identity, tag or payload validation failed");
                }
                if message.transfer_count() != 1 {
                    fail("K3 IPC capability transfer count mismatch");
                }
                let receiver = Pid(PID_B.load(Ordering::Acquire));
                let received_handle = IpcHandle::from_raw(message.transfers()[0].handle);
                let transfer_rights = {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: &mut **scheduler,
                        sync: &mut **sync,
                    };
                    let rights = match ipc.rights_of(receiver, received_handle) {
                        Ok(rights) => rights,
                        Err(_) => fail("K3 IPC transferred capability was not installed for B"),
                    };
                    if ipc
                        .close_handle(&mut ipc_env, receiver, received_handle)
                        .is_err()
                    {
                        fail("K3 IPC receiver could not close transferred capability");
                    }
                    rights
                };
                if !transfer_rights.contains(Rights::SEND)
                    || !transfer_rights.contains(Rights::RECV)
                {
                    fail("K3 IPC transferred capability rights were not preserved");
                }
                crate::serial("EUK: K3 live IPC request received; transferred rights verified\n");
                let mut saved = match env.saved_b_frame.take() {
                    Some(saved) => saved,
                    None => fail("blocked process B syscall frame was not retained"),
                };
                if saved.rdi != USER_IPC_VA || saved.rsi < message.payload().len() as u64 {
                    fail("process B IPC output buffer arguments were not retained");
                }
                let space_ptr = NEXT_SPACE.load(Ordering::Acquire);
                if space_ptr.is_null() {
                    fail("process B address space missing during IPC resume");
                }
                let mut physical = DirectPhys;
                // SAFETY: NEXT_SPACE points to process B's live D5 address space; copy_to_user
                // validates the complete destination range and its write permissions.
                if unsafe { &*space_ptr }
                    .copy_to_user(&mut physical, saved.rdi, message.payload())
                    .is_err()
                {
                    fail("D6 IPC payload copy_to_user failed");
                }
                saved.rax = message.payload().len() as u64;
                saved.rdx = message.tag;
                *frame = saved;
                let next = NEXT_CR3.load(Ordering::Acquire);
                if unsafe { cr3_switch::activate_cr3_value(next) }.is_err() {
                    fail("process B CR3 activation after IPC resume failed");
                }
                env.active_cr3 = next;
                ACTIVE_SPACE.store(NEXT_SPACE.load(Ordering::Acquire), Ordering::Release);
                ACTIVE_PROCESS.store(2, Ordering::Release);
                PENDING_SWITCH.store(1, Ordering::Release);
                crate::serial("EUK: K3 D6 IPC send/block/wake/resume accepted\n");
                crate::serial("EUK: K3 process A complete; switched to process B CR3\n");
            }
            _ => fail("unexpected syscall from process A"),
        },
        2 => match frame.rax {
            n if n == Sysno::IpcReceive as u64 => {
                if frame.rdi != USER_IPC_VA {
                    frame.rax = SyscallError::Fault as i64 as u64;
                    crate::serial("EUK: K3 IPC invalid copy-out pointer rejected\n");
                    return;
                }
                if frame.rsi == 0 || frame.rsi > MAX_PAYLOAD as u64 {
                    frame.rax = SyscallError::Inval as i64 as u64;
                    return;
                }
                require_stage(&STAGE_B, 0, 1, "process B IPC receive out of order");
                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("scheduler has no current process B thread"),
                };
                if processes
                    .live_owner_identity(current)
                    .map(|identity| identity.0)
                    != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("scheduler current thread is not process B");
                }
                env.saved_b_frame = Some(*frame);
                let status = {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ipc_handle_b,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: &mut **scheduler,
                        sync: &mut **sync,
                    };
                    ipc.receive_blocking(
                        &mut ipc_env,
                        IpcContext::THREAD,
                        Pid(PID_B.load(Ordering::Acquire)),
                        *ipc_handle_b,
                        None,
                    )
                };
                if !matches!(status, Ok(RecvStatus::Blocked)) {
                    fail("process B D6 IPC receive did not block on the empty endpoint");
                }
                let selected = match env.scheduler.schedule() {
                    Ok(switch) => switch,
                    Err(_) => fail("scheduler failed to select process A after process B blocked"),
                };
                if selected.prev != Some(current)
                    || processes
                        .live_owner_identity(selected.next)
                        .map(|identity| identity.0)
                        != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("scheduler did not select process A after process B blocked");
                }
                let next = PROCESS_A_CR3.load(Ordering::Acquire);
                if next == 0 || unsafe { cr3_switch::activate_cr3_value(next) }.is_err() {
                    fail("process A CR3 activation after process B IPC block failed");
                }
                env.active_cr3 = next;
                ACTIVE_SPACE.store(PROCESS_A_SPACE.load(Ordering::Acquire), Ordering::Release);
                ACTIVE_PROCESS.store(1, Ordering::Release);
                PENDING_SWITCH.store(2, Ordering::Release);
                *frame = env.frame_a;
                crate::serial("EUK: K3 D6 IPC receiver blocked; scheduler selected process A\n");
            }
            n if n == UNKNOWN_SYSCALL => {
                require_stage(&STAGE_B, 2, 3, "process B unknown syscall out of order");
                frame.rax = SyscallError::NoSys as i64 as u64;
            }
            n if n == Sysno::GetPid as u64 => {
                require_stage(&STAGE_B, 1, 2, "process B getpid out of order");
                if PENDING_SWITCH.swap(0, Ordering::AcqRel) != 1 {
                    fail("process B resumed without completing the A-to-B scheduler handoff");
                }
                let (processes, env) = unsafe { runtime_state() };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("scheduler has no current process B thread"),
                };
                if env.scheduler.switch_complete(env.thread_a).is_err()
                    || processes
                        .live_owner_identity(current)
                        .map(|identity| identity.0)
                        != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("scheduler failed to complete process A to B handoff");
                }
                frame.rax = PID_B.load(Ordering::Acquire);
            }
            n if n == Sysno::Write as u64 => {
                let stage = STAGE_B.load(Ordering::Acquire);
                if stage == 3 {
                    require_stage(&STAGE_B, 3, 4, "process B write out of order");
                    let result = user_write(frame, b"process-B");
                    if result != b"process-B".len() as i64 {
                        fail("process B user write length mismatch");
                    }
                    frame.rax = result as u64;
                } else if stage == 4 {
                    require_stage(&STAGE_B, 4, 5, "process B invalid write out of order");
                    let result = user_write(frame, b"process-B");
                    if result != SyscallError::Fault as i64 {
                        fail("process B invalid user pointer was not rejected");
                    }
                    frame.rax = result as u64;
                    crate::serial("EUK: K3 process B invalid user pointer rejected\n");
                } else {
                    fail("process B unexpected write syscall");
                }
            }
            n if n == Sysno::Yield as u64 => {
                require_stage(&STAGE_B, 5, 6, "process B completion out of order");
                if frame.rdi != PROCESS_B_MAGIC
                    || read_word(&DirectPhys, DATA_PA_B.load(Ordering::Acquire)) != PROCESS_B_ARG
                    || read_word(&DirectPhys, DATA_PA_A.load(Ordering::Acquire)) != PROCESS_A_ARG
                {
                    fail("process B private data or process A isolation was corrupted");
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
                let ipc_cleanup = {
                    let K3ProcessEnv {
                        scheduler,
                        sync,
                        ipc,
                        ..
                    } = env;
                    let mut ipc_env = IpcEnv {
                        sched: &mut **scheduler,
                        sync: &mut **sync,
                    };
                    let close_a =
                        ipc.destroy_process(&mut ipc_env, Pid(PID_A.load(Ordering::Acquire)));
                    let close_b =
                        ipc.destroy_process(&mut ipc_env, Pid(PID_B.load(Ordering::Acquire)));
                    (
                        close_a,
                        close_b,
                        ipc.check_invariants(),
                        sync.live_objects() == 0 && sync.waiting_threads() == 0,
                    )
                };
                if ipc_cleanup.0.is_err()
                    || ipc_cleanup.1.is_err()
                    || ipc_cleanup.2.is_err()
                    || !ipc_cleanup.3
                {
                    fail("D6 IPC process endpoint teardown/invariants failed");
                }

                let handle_a = match processes.root() {
                    Some(handle) => handle,
                    None => fail("D5 root process A missing during teardown"),
                };
                let handle_b = match processes.owner_of(current) {
                    Some(handle) => handle,
                    None => fail("D5 process B owner missing during teardown"),
                };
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
        _ => fail("K3 syscall from unknown active process"),
    }
}

/// Handles a classified ring-3 fault by terminating process B and restoring process A's
/// saved continuation. A's next syscall collects B's terminated thread and address space,
/// then reaps B's Zombie process slot through the parent wait path.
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
    if processes.owner_of(env.thread_a) != Some(handle_a)
        || processes
            .live_owner_identity(env.thread_a)
            .map(|identity| identity.0)
            != Some(PID_A.load(Ordering::Acquire))
    {
        fail("user-fault containment cannot prove surviving process A ownership");
    }
    if processes
        .live_owner_identity(current)
        .map(|identity| identity.0)
        != Some(PID_B.load(Ordering::Acquire))
        || processes.live() != 2
    {
        fail("user-fault containment process identity/count mismatch");
    }
    let pid_b = Pid(PID_B.load(Ordering::Acquire));
    let cleanup = {
        let K3ProcessEnv {
            scheduler,
            sync,
            ipc,
            ..
        } = env;
        let mut ipc_env = IpcEnv {
            sched: &mut **scheduler,
            sync: &mut **sync,
        };
        (
            ipc.destroy_process(&mut ipc_env, pid_b),
            ipc.check_invariants(),
        )
    };
    if cleanup.0.is_err() || cleanup.1.is_err() {
        fail("D6 faulted process capability/IPC cleanup failed");
    }
    if processes.exit(env, handle_b, ExitStatus::Code(-1)).is_err()
        || env.scheduler.terminate_current(-1).is_err()
        || env.scheduler.wake(env.thread_a).is_err()
    {
        fail("D5 faulted process termination or surviving-thread wake failed");
    }
    let selected = match env.scheduler.schedule() {
        Ok(switch) => switch,
        Err(_) => fail("scheduler failed to resume surviving process A"),
    };
    if selected.prev != Some(current) || selected.next != env.thread_a {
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
    env.faulted_handle_b = Some(handle_b);
    let physical = DirectPhys;
    let pa = DATA_PA_A.load(Ordering::Acquire);
    let pb = DATA_PA_B.load(Ordering::Acquire);
    if pa == pb
        || read_word(&physical, pa) != PROCESS_A_ARG
        || read_word(&physical, pb) != PROCESS_B_ARG
    {
        fail("user-fault containment lost process-private data isolation");
    }
    crate::serial(
        "EUK: K3 process B marked exiting; resource reap deferred until survivor syscall\n",
    );
    let space_a = PROCESS_A_SPACE.load(Ordering::Acquire);
    if space_a.is_null() {
        fail("surviving process A address-space pointer missing");
    }
    ACTIVE_SPACE.store(space_a, Ordering::Release);
    ACTIVE_PROCESS.store(1, Ordering::Release);
    PENDING_SWITCH.store(0, Ordering::Release);
    *frame = env.frame_a;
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
            .map_anon(&mut physical, frames, USER_IPC_VA, 4096, Perms::rw())
            .is_err()
        || space_b
            .load_bytes(&mut physical, USER_MSG_VA, MSG_B)
            .is_err()
    {
        fail("process B private user mappings");
    }

    // D5 remains the sole process identity/ownership authority. The existing D3 dispatcher
    // owns the one scheduler and KThreadStacks supplies a real kernel stack for every process
    // thread; no parallel scheduler or process manager is introduced.
    if !dispatch::install_hooks(&K3_CPU_HOOKS) {
        fail("K3 dispatcher hooks were already installed");
    }
    switch::install_hooks(k3_first_run, k3_thread_exit);
    unsafe extern "C" {
        static __text_start: u8;
        static __text_end: u8;
    }
    let pool_lo = core::ptr::addr_of_mut!(K3_STACK_POOL) as usize;
    let pool = match StackPool::new(
        pool_lo as u64,
        K3_STACK_POOL_BYTES as u64,
        K3_STACK_BYTES,
        crate::MAP_LIMIT as u64,
    ) {
        Ok(pool) => pool,
        Err(_) => fail("K3 per-thread kernel stack pool"),
    };
    let config = KThreadConfig {
        text_start: core::ptr::addr_of!(__text_start) as usize as u64,
        text_end: core::ptr::addr_of!(__text_end) as usize as u64,
        trampoline: switch::trampoline_address(),
    };
    let kernel = match Kernel::new(
        config,
        pool,
        K3StackMem { lo: pool_lo, hi: pool_lo + K3_STACK_POOL_BYTES },
    ) {
        Ok(kernel) => kernel,
        Err(_) => fail("K3 dispatcher kernel/stack owner initialization"),
    };
    K3_KERNEL.install(kernel);
    let scheduler = &K3_SCHEDULER;
    if scheduler.create_idle(k3_entry(k3_idle), 0).is_err() {
        fail("K3 dispatcher idle-thread creation");
    }
    // SAFETY: K3 is explicitly single-BSP; these static cells are accessed only by this
    // non-returning runtime and its serialized syscall handler.
    let sync = unsafe { &mut *K3_SYNC_STORAGE.0.get() };
    let ipc = unsafe { &mut *K3_IPC_STORAGE.0.get() };
    if ipc.check_invariants().is_err() || sync.live_objects() != 0 || sync.waiting_threads() != 0 {
        fail("K3 static D6 IPC/SyncDomain storage is not clean at startup");
    }
    // Start B first so its user-origin receive blocks before A sends the message. Both
    // threads are created by the existing dispatcher, which allocates and owns their stacks.
    let priority = Priority::new(4).unwrap();
    let thread_b = match scheduler.create(k3_entry(k3_process_entry), PROCESS_B_ARG, priority) {
        Ok(thread) => thread,
        Err(_) => fail("D5 process B thread/stack allocation"),
    };
    let thread_a = match scheduler.create(k3_entry(k3_process_entry), PROCESS_A_ARG, priority) {
        Ok(thread) => thread,
        Err(_) => fail("D5 process A thread/stack allocation"),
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

    let pid_a = Pid(launch_a.pid.0);
    let pid_b = Pid(launch_b.pid.0);
    if ipc.register_process(pid_a).is_err() || ipc.register_process(pid_b).is_err() {
        fail("K3 D6 IPC process registration");
    }
    let (ipc_handle_a, ipc_handle_b, transfer_handle_a, _transfer_handle_b) = {
        let mut ipc_env = IpcEnv {
            sched: &mut scheduler,
            sync: &mut *sync,
        };
        let (ipc_handle_a, ipc_handle_b) = match ipc.create_pair(&mut ipc_env, pid_a, pid_b) {
            Ok(pair) => pair,
            Err(_) => fail("K3 D6 IPC endpoint-pair creation"),
        };
        let (transfer_handle_a, transfer_handle_b) =
            match ipc.create_pair(&mut ipc_env, pid_a, pid_b) {
                Ok(pair) => pair,
                Err(_) => fail("K3 D6 capability-transfer endpoint-pair creation"),
            };
        (
            ipc_handle_a,
            ipc_handle_b,
            transfer_handle_a,
            transfer_handle_b,
        )
    };
    if ipc.check_invariants().is_err() {
        fail("K3 D6 IPC invariants after endpoint-pair creation");
    }

    crate::serial("EUK: K3 dispatcher owns distinct per-process kernel stacks\n");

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
    PROCESS_A_CR3.store(launch_a.cr3, Ordering::Release);
    KERNEL_CR3.store(kernel_root, Ordering::Release);
    NEXT_SPACE.store(space_ptr_b, Ordering::Release);
    PROCESS_A_SPACE.store(space_ptr_a, Ordering::Release);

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
    crate::serial("EUK: K3 D6 IPC endpoint pair registered for both processes\n");
    crate::serial("EUK: K3 activating process B CR3\n");

    let mut process_env = core::pin::pin!(K3ProcessEnv {
        physical: &mut physical,
        frames,
        scheduler,
        sync: &mut *sync,
        ipc,
        ipc_handle_a,
        ipc_handle_b,
        transfer_handle_a,
        thread_a,
        thread_b,
        frame_a,
        faulted_handle_b: None,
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

    // The first real dispatcher switch selects B, activates its D5 CR3, and installs its
    // own TSS.RSP0/SYSCALL stack before the new-thread trampoline enters ring 3.
    // SAFETY: U4 is armed, both process roots share the verified kernel upper half, the K3
    // dispatcher hooks are installed, and all scheduler/process state is pinned and published.
    if unsafe { dispatch::reschedule(&K3_KERNEL) }.is_err() {
        fail("K3 initial architecture context switch failed");
    }
    fail("K3 bootstrap context unexpectedly resumed after process execution");
}
