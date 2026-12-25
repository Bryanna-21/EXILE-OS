//! Opt-in K3 ring-3 D5/D6 integration runtime with an AP process/syscall smoke path.
//!
//! Loads a static ELF into two BSP-owned D5 address spaces. Process B is registered
//! as the D6 "echo" service; process A receives only LOOKUP while B receives only REGISTER.
//! A connects through the D6 service directory, B accepts the channel, receives the request and
//! sends a Response from ring 3. B then deliberately faults so D6 service cleanup and D5
//! process-local fault containment can be observed by the surviving client.
//! A queued message may be delivered immediately; only an empty endpoint enters the
//! block/resume path. Both paths converge on the same validated delivery checks.
//!
//! This is a fixed service fixture, not a general dynamic service launcher. It demonstrates
//! BSP-owned D6 directory authorization and IPC request/
//! response, capability transfer, service crash cleanup, CPU-qualified D5 thread ownership,
//! per-CPU kernel stacks/CR3/TSS/syscall state, and an AP ring-3 GetPid/Write/Exit smoke process.
//! The D6 IPC wait-queue fixture remains BSP-owned; AP process C deliberately does not use IPC.
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU64, AtomicUsize, Ordering};

use crate::address_space::{AddressSpace, FrameAlloc, Perms, PhysMem};
use crate::d6::capability::Rights;
use crate::d6::handle::Handle as IpcHandle;
use crate::d6::ipc_message::{
    MAX_PAYLOAD, MAX_WIRE_LEN, Message, MsgFlags, MsgKind, TransferRequest,
};
use crate::d6::ipc_wait::{Context as IpcContext, Env as IpcEnv, RecvStatus};
use crate::d6::object::Error as IpcError;
use crate::d6::service::{Access, NoRestart, RestartPolicy, ServiceLimits};
use crate::dispatch::{self, Cluster, CpuHooks, Kernel, KernelSlot};
use crate::frame::TrapFrame;
use crate::g4::loader;
use crate::gdt::{USER_CODE, USER_DATA};
#[cfg(euk_k_service)]
use crate::k_service::{
    ExitKind, ServiceId, ServiceImage, ServiceImageCatalog, ServiceState, ServiceTable,
    ServiceThreadFactory, launch_catalog_service,
};
use crate::k3::address_space_registry::{AddressSpaceRegistry, Binding as AddressSpaceBinding};
use crate::k3::cr3_switch;
use crate::k3::ipc_runtime::K3IpcRuntime;
use crate::kstack::{GUARD_BYTES, StackPool};
use crate::kthread::{
    Config as KThreadConfig, Error as KThreadError, MemError, StackMemory, ThreadParams,
};
use crate::nebula_memory_contract::{PhysAddr, PhysicalMemory};
use crate::process::{
    EnvError, ExitStatus, Limits, Pid, ProcHandle, ProcState, ProcessEnv, ProcessTable,
};
use crate::sched::{BlockOutcome, Scheduler, SleepOutcome, WakeOutcome};
use crate::smp::ticket_lock::{TicketGuard, TicketLock};
use crate::switch;
use crate::sync::SyncDomain;
use crate::thread::{BlockReason, Error as ThreadError, Priority};
use crate::tls::TlsContext;
use crate::u2::boot_adapter::KernelFrames;
use crate::u3::hw::DirectPhys;
use crate::usermode::{
    HwUserMsr, MAX_SLEEP_TICKS, SyscallError, Sysno, USER_END, USER_RFLAGS, USER_START, UserError,
    enter_user, install_syscall_hooks, program_syscall, syscall_entry_address,
};

const USER_ELF: &[u8] = include_bytes!("../../build/k3-ring3-user.elf");
const USER_DATA_VA: u64 = 0x0060_0000;
const USER_MSG_VA: u64 = 0x0060_1000;
const USER_IPC_VA: u64 = 0x0060_2000;
const IPC_TAG: u64 = 0xCAFE;
const MSG_A: &[u8] = b"process-A";
const MSG_B: &[u8] = b"process-B";
const MSG_C: &[u8] = b"K3 AP USER_OK\n";
const PROCESS_A_ARG: u64 = 0xA;
const PROCESS_B_ARG: u64 = 0xB;
const PROCESS_C_ARG: u64 = 0xC;
const UNKNOWN_SYSCALL: u64 = 0xFFFF_FFFF;
const PROCESS_A_MAGIC: u64 = 0x4B33_5F50_524F_4341;
const PROCESS_B_MAGIC: u64 = 0x4B33_5F50_524F_4342;

static K3_LIVE_PROCESSES: AtomicU8 = AtomicU8::new(0);
static PID_A: AtomicU64 = AtomicU64::new(0);
static PID_B: AtomicU64 = AtomicU64::new(0);
static PID_C: AtomicU64 = AtomicU64::new(0);
static K3_AP_USER_WRITE_SEEN: AtomicBool = AtomicBool::new(false);
static STAGE_A: AtomicU8 = AtomicU8::new(0);
static STAGE_B: AtomicU8 = AtomicU8::new(0);
static KERNEL_CR3: AtomicU64 = AtomicU64::new(0);
static PROCESS_TABLE_PTR: AtomicPtr<ProcessTable<4>> = AtomicPtr::new(core::ptr::null_mut());
static PROCESS_ENV_PTR: AtomicPtr<K3ProcessEnv<'static>> = AtomicPtr::new(core::ptr::null_mut());
const K3_HANDOFF_EVENT: u32 = 0x4B33_0001;
const K3_ADDRESS_SPACE_A: crate::thread::AddressSpaceId = 1;
const K3_ADDRESS_SPACE_B: crate::thread::AddressSpaceId = 2;
const K3_ADDRESS_SPACE_C: crate::thread::AddressSpaceId = 3;
static DATA_PA_A: AtomicU64 = AtomicU64::new(0);
static DATA_PA_B: AtomicU64 = AtomicU64::new(0);

// D5 process ownership remains BSP-pinned until thread handles are CPU-qualified. APs use
// their own KernelSlot and kernel-only idle thread; shared process/IPC state is ticket-locked.
struct StaticCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for StaticCell<T> {}

static K3_IPC_STORAGE: StaticCell<K3IpcRuntime> = StaticCell(UnsafeCell::new(K3IpcRuntime::new()));
static K3_ADDRESS_SPACES: AddressSpaceRegistry<4> = AddressSpaceRegistry::new();
static K3_SYNC_STORAGE: StaticCell<SyncDomain<4, 96>> =
    StaticCell(UnsafeCell::new(SyncDomain::new()));

const K3_STACK_SLOTS: usize = 4;
const K3_STACK_BYTES: u64 = 16 * 1024;
const K3_STACK_POOL_BYTES_PER_CPU: usize =
    (K3_STACK_SLOTS as u64 * (K3_STACK_BYTES + GUARD_BYTES)) as usize;
const K3_STACK_POOL_BYTES: usize = K3_STACK_POOL_BYTES_PER_CPU * crate::smp::MAX_CPUS;
const _: () = assert!(K3_STACK_POOL_BYTES_PER_CPU % 4096 == 0);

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

static K3_CLUSTER: Cluster<4, K3StackMem, { crate::smp::MAX_CPUS }> = Cluster::new();
static K3_CLUSTER_READY: AtomicBool = AtomicBool::new(false);
static K3_AP_SCHEDULERS_ONLINE: AtomicUsize = AtomicUsize::new(0);

struct K3Scheduler {
    cluster: &'static Cluster<4, K3StackMem, { crate::smp::MAX_CPUS }>,
}

static K3_SCHEDULER: K3Scheduler = K3Scheduler {
    cluster: &K3_CLUSTER,
};
static K3_EXIT_PENDING: StaticCell<
    [Option<(crate::thread::Handle, ProcHandle, i32)>; crate::smp::MAX_CPUS],
> = StaticCell(UnsafeCell::new([None; crate::smp::MAX_CPUS]));
#[cfg(euk_k_service)]
static K3_SERVICE_TABLE_PTR: AtomicPtr<ServiceTable<4>> = AtomicPtr::new(core::ptr::null_mut());
/// Serializes every mutable access to the pinned K3 process table and environment. The ticket
/// lock masks local IRQs and preemption while held; it must never span a scheduler switch.
type K3RuntimeGuard = TicketGuard<'static, ()>;
static K3_RUNTIME_LOCK: TicketLock<()> = TicketLock::new(());
static K3_CR3_A: AtomicU64 = AtomicU64::new(0);
static K3_CR3_B: AtomicU64 = AtomicU64::new(0);
static K3_CR3_C: AtomicU64 = AtomicU64::new(0);
static K3_SPACE_A: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static K3_SPACE_B: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static K3_SPACE_C: AtomicPtr<AddressSpace> = AtomicPtr::new(core::ptr::null_mut());
static K3_STACK_TOP_A: AtomicU64 = AtomicU64::new(0);
static K3_STACK_TOP_B: AtomicU64 = AtomicU64::new(0);
static K3_STACK_TOP_C: AtomicU64 = AtomicU64::new(0);
static K3_STACK_SWITCHES: AtomicU64 = AtomicU64::new(0);

impl K3Scheduler {
    fn local_slot(&self) -> &'static KernelSlot<4, K3StackMem> {
        self.cluster
            .local()
            .unwrap_or_else(|| fail("K3 has no dispatcher installed for the current CPU"))
    }

    fn with<R>(&self, f: impl FnOnce(&mut Scheduler<4>) -> R) -> R {
        self.local_slot().with(|kernel| f(kernel.sched_mut()))
    }

    fn create_in_space(
        &self,
        entry: u64,
        arg: u64,
        priority: Priority,
        address_space: crate::thread::AddressSpaceId,
    ) -> Result<crate::thread::Handle, KThreadError> {
        self.local_slot().with(|kernel| {
            kernel.create_in_space(
                ThreadParams {
                    entry,
                    arg,
                    priority,
                },
                address_space,
            )
        })
    }

    fn create_in_space_on(
        &self,
        cpu: usize,
        entry: u64,
        arg: u64,
        priority: Priority,
        address_space: crate::thread::AddressSpaceId,
    ) -> Result<crate::thread::Handle, KThreadError> {
        let slot = self
            .cluster
            .slot(cpu)
            .unwrap_or_else(|| fail("K3 target CPU has no dispatcher slot"));
        slot.with(|kernel| {
            kernel.create_in_space(
                ThreadParams {
                    entry,
                    arg,
                    priority,
                },
                address_space,
            )
        })
    }

    fn create_idle(&self, entry: u64, arg: u64) -> Result<crate::thread::Handle, KThreadError> {
        self.local_slot()
            .with(|kernel| kernel.create_idle(entry, arg))
    }

    fn current(&self) -> Option<crate::thread::Handle> {
        self.local_slot().with(|kernel| kernel.sched().current())
    }

    fn check_invariants(&self) -> Result<(), &'static str> {
        self.local_slot()
            .with(|kernel| kernel.sched().check_invariants())
    }

    fn kill(&self, thread: crate::thread::Handle, status: i32) -> Result<(), ThreadError> {
        self.with(|scheduler| scheduler.kill(thread, status))
    }

    fn kill_on(
        &self,
        cpu: usize,
        thread: crate::thread::Handle,
        status: i32,
    ) -> Result<(), ThreadError> {
        let slot = self
            .cluster
            .slot(cpu)
            .unwrap_or_else(|| fail("K3 kill target CPU has no dispatcher slot"));
        slot.with(|kernel| kernel.sched_mut().kill(thread, status))
    }

    fn reap(&self, thread: crate::thread::Handle) -> Result<i32, KThreadError> {
        self.local_slot().with(|kernel| kernel.destroy(thread))
    }

    fn reap_on(&self, cpu: usize, thread: crate::thread::Handle) -> Result<i32, KThreadError> {
        let slot = self
            .cluster
            .slot(cpu)
            .unwrap_or_else(|| fail("K3 reap target CPU has no dispatcher slot"));
        slot.with(|kernel| kernel.destroy(thread))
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

fn k3_local_slot() -> &'static KernelSlot<4, K3StackMem> {
    K3_CLUSTER
        .local()
        .unwrap_or_else(|| fail("K3 dispatcher slot is unavailable on this CPU"))
}

fn k3_entry(f: extern "sysv64" fn(u64) -> i32) -> u64 {
    f as *const () as usize as u64
}

// This runtime owns one per-CPU dispatcher cluster and one pinned, globally serialized D5
// ProcessTable/ProcessEnv. D6 IPC wait queues remain BSP-owned; AP threads use CPU-qualified D5
// ownership and their own dispatcher/architecture state.
/// Establishes the BSP CpuLocal/GS contract for both standalone K3 and K3-after-SMP
/// startup. The default non-SMP boot path does not otherwise initialize the CPU-local table.
fn ensure_bsp_cpu_local() {
    let slot = crate::smp::cpu_local::cpu(0)
        .unwrap_or_else(|| fail("K3 BSP CpuLocal slot is unavailable"));
    if slot.self_ptr.load(Ordering::Acquire) == 0 {
        let stack_pointer: u64;
        // SAFETY: reading the current ring-0 stack pointer is valid in the boot context.
        unsafe {
            core::arch::asm!(
                "mov {}, rsp",
                out(reg) stack_pointer,
                options(nomem, nostack, preserves_flags)
            );
        }
        let stack_top = stack_pointer & !0xF;
        if crate::smp::cpu_local::init_slot(0, 0, stack_top).is_err() {
            fail("K3 could not initialize BSP CpuLocal");
        }
    }
    if crate::smp::cpu_local::install_gs(0).is_err() || crate::smp::cpu_local::current_id() != 0 {
        fail("K3 could not establish BSP GS ownership");
    }
}

fn k3_cpu_id() -> usize {
    crate::smp::cpu_local::current_id() as usize
}

fn k3_require_bsp() {
    if crate::smp::cpu_local::current_id() != 0 {
        fail("K3 BSP-only timer or idle path was entered on an application processor");
    }
}
fn k3_irq_save() -> bool {
    crate::smp::preempt::irq_save()
}
fn k3_irq_restore(was_enabled: bool) {
    crate::smp::preempt::irq_restore(was_enabled);
}
fn k3_preempt_disable() {
    if crate::smp::preempt::disable().is_err() {
        fail("K3 preemption-disable overflow");
    }
}
fn k3_preempt_enable() {
    match crate::smp::preempt::enable() {
        Ok(true) => crate::smp::cpu_local::current()
            .need_resched
            .store(true, Ordering::Release),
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
fn k3_set_resched() {
    crate::smp::cpu_local::current()
        .need_resched
        .store(true, Ordering::Release);
}
fn k3_take_resched() -> bool {
    crate::smp::cpu_local::current()
        .need_resched
        .swap(false, Ordering::AcqRel)
}
fn k3_kick_cpu(cpu: usize) {
    if cpu >= crate::smp::MAX_CPUS {
        fail("K3 reschedule target CPU is out of range");
    }
    let local = crate::smp::cpu_local::current();
    if cpu == local.id() as usize {
        local.need_resched.store(true, Ordering::Release);
        return;
    }
    let mut sender = crate::smp::ipi::HwSender;
    if crate::smp::ipi::send(
        &mut sender,
        crate::smp::ipi::IpiKind::Reschedule,
        cpu as u32,
    )
    .is_err()
    {
        fail("K3 remote reschedule IPI delivery failed");
    }
}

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
    sync: *mut SyncDomain<4, 96>,
    ipc: *mut K3IpcRuntime,
    ipc_handle_a: IpcHandle,
    ipc_handle_b: IpcHandle,
    transfer_handle_a: IpcHandle,
    thread_a: crate::thread::Handle,
    cpu_a: u32,
    thread_b: crate::thread::Handle,
    cpu_b: u32,
    thread_c: Option<crate::thread::Handle>,
    cpu_c: Option<u32>,
    handle_c: Option<ProcHandle>,
    faulted_handle_b: Option<ProcHandle>,
}

impl K3ProcessEnv<'_> {
    fn sync_counts(&self) -> (usize, usize) {
        self.scheduler.with(|_| {
            // SAFETY: K3_RUNTIME_LOCK and the local scheduler lock serialize D6 sync-domain access;
            // the timer handler takes the same runtime ticket before touching these cells.
            let sync = unsafe { &*self.sync };
            (sync.live_objects(), sync.waiting_threads())
        })
    }

    fn with_ipc<R>(&mut self, f: impl FnOnce(&mut K3IpcRuntime, &mut IpcEnv<'_, 4, 96>) -> R) -> R {
        if crate::smp::cpu_local::current_id() != 0 {
            fail("K3 D6 IPC runtime is restricted to its BSP-owned wait queues");
        }
        let scheduler = self.scheduler;
        let sync_ptr = self.sync;
        let ipc_ptr = self.ipc;
        scheduler.with(|sched| {
            // SAFETY: these pointers name static K3 cells. K3_RUNTIME_LOCK and the local scheduler
            // lock are held, and local interrupts are masked before creating mutable references.
            let sync = unsafe { &mut *sync_ptr };
            let ipc = unsafe { &mut *ipc_ptr };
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

    fn current_cpu(&self) -> u32 {
        crate::smp::cpu_local::current_id()
    }

    fn active_cr3(&self) -> u64 {
        crate::smp::cpu_local::current().active_cr3()
    }

    #[cfg(euk_k4_smp)]
    fn address_space_active(&self, cr3: u64) -> bool {
        self.active_cr3() == cr3 || crate::k4::cross_cpu_teardown::active_on_any_cpu(cr3)
    }

    #[cfg(all(euk_k4_smp, target_arch = "x86_64", not(test)))]
    fn invalidate_address_space(&mut self, cr3: u64) -> Result<(), EnvError> {
        match crate::k4::cross_cpu_teardown::invalidate_before_reclaim(cr3) {
            Ok(()) => {
                crate::serial(
                    "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim\n",
                );
                Ok(())
            }
            Err(crate::k4::cross_cpu_teardown::ReclaimGateError::ActiveOnCpu { .. }) => {
                Err(EnvError::StillOnCpu)
            }
            Err(_) => Err(EnvError::TlbUncertain),
        }
    }

    #[cfg(all(euk_k4_smp, target_arch = "x86_64", not(test)))]
    fn destroy_address_space(
        &mut self,
        space: &mut AddressSpace,
    ) -> Result<(), crate::process::Error> {
        // Hold the CR3-transition gate across both the all-CPU shootdown and the actual
        // page-table/frame destruction. No CPU can reactivate this root between those steps.
        let transition = crate::k4::cross_cpu_teardown::lock_address_space_transitions()
            .map_err(|_| crate::process::Error::Env(EnvError::TlbUncertain))?;
        match crate::k4::cross_cpu_teardown::invalidate_before_reclaim_locked(
            &transition,
            space.cr3_value(),
        ) {
            Ok(()) => {
                crate::serial(
                    "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim\\n",
                );
            }
            Err(crate::k4::cross_cpu_teardown::ReclaimGateError::ActiveOnCpu { .. }) => {
                return Err(crate::process::Error::SpaceActive);
            }
            Err(_) => return Err(crate::process::Error::Env(EnvError::TlbUncertain)),
        }
        let space_ptr = space as *mut AddressSpace;
        let (mem, frames) = self.phys();
        space
            .destroy(mem, frames)
            .map_err(crate::process::Error::Space)?;
        // D5 has completed the cross-CPU active-root check before this mapping is retired.
        // Remove by the owned AddressSpace pointer, not by a fixed A/B/C process label.
        let _ = K3_ADDRESS_SPACES.remove_by_space(space_ptr as usize);
        if K3_SPACE_A.load(Ordering::Acquire) == space_ptr {
            K3_SPACE_A.store(core::ptr::null_mut(), Ordering::Release);
            K3_CR3_A.store(0, Ordering::Release);
        }
        if K3_SPACE_B.load(Ordering::Acquire) == space_ptr {
            K3_SPACE_B.store(core::ptr::null_mut(), Ordering::Release);
            K3_CR3_B.store(0, Ordering::Release);
        }
        if K3_SPACE_C.load(Ordering::Acquire) == space_ptr {
            K3_SPACE_C.store(core::ptr::null_mut(), Ordering::Release);
            K3_CR3_C.store(0, Ordering::Release);
        }
        Ok(())
    }

    fn kill_thread(&mut self, thread: crate::thread::Handle, status: i32) -> Result<(), EnvError> {
        self.kill_thread_on(self.current_cpu(), thread, status)
    }

    fn kill_thread_on(
        &mut self,
        cpu: u32,
        thread: crate::thread::Handle,
        status: i32,
    ) -> Result<(), EnvError> {
        match self.scheduler.kill_on(cpu as usize, thread, status) {
            Ok(()) => Ok(()),
            Err(ThreadError::Stale) => Err(EnvError::Gone),
            Err(_) => Err(EnvError::Failed),
        }
    }

    fn reap_thread(&mut self, thread: crate::thread::Handle) -> Result<(), EnvError> {
        self.reap_thread_on(self.current_cpu(), thread)
    }

    fn reap_thread_on(&mut self, cpu: u32, thread: crate::thread::Handle) -> Result<(), EnvError> {
        match self.scheduler.reap_on(cpu as usize, thread) {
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

/// Returns the pinned process table and process environment while the caller holds the
/// global K3 runtime ticket. Returned borrows are tied to that guard.
///
/// # Safety
/// The pointers are published only by run(), whose stack frame never returns. Callers must end
/// both mutable borrows and drop the guard before any dispatcher context switch. Timer IRQ code
/// never calls this function; it borrows the static D6 cells only under the scheduler lock.
unsafe fn runtime_state<'a>(
    _guard: &'a K3RuntimeGuard,
) -> (&'a mut ProcessTable<4>, &'a mut K3ProcessEnv<'static>) {
    let processes = PROCESS_TABLE_PTR.load(Ordering::Acquire);
    let env = PROCESS_ENV_PTR.load(Ordering::Acquire);
    if processes.is_null() || env.is_null() {
        fail("K3 process runtime state is not initialized");
    }
    // SAFETY: run() pins both objects for the non-returning runtime, and the required ticket
    // guard serializes access across CPUs for the lifetime of the returned borrows.
    unsafe { (&mut *processes, &mut *env) }
}

// Consuming these references ends their exclusive borrows before a dispatcher context switch.
// The pinned objects remain owned by run(); only the temporary references are released.
#[inline(always)]
fn release_runtime_state<'a>(
    _processes: &'a mut ProcessTable<4>,
    _env: &'a mut K3ProcessEnv<'static>,
) {
}

#[inline(always)]
fn release_process_env(_env: &mut K3ProcessEnv<'static>) {}

fn k3_switch_thread(
    _thread: crate::thread::Handle,
    stack_top: u64,
    address_space: crate::thread::AddressSpaceId,
) {
    let kernel_root = KERNEL_CR3.load(Ordering::Acquire);
    if kernel_root == 0 {
        fail("K3 switch hook has no kernel root");
    }
    // Address-space ownership is read from the canonical scheduler's SwitchPlan.
    // This avoids a second thread-to-space authority in the architecture hook.
    let (cr3, pid, space, active) = if address_space == crate::thread::KERNEL_ADDRESS_SPACE {
        (kernel_root, 0, core::ptr::null_mut(), 0)
    } else {
        let binding = K3_ADDRESS_SPACES.lookup(address_space).unwrap_or_else(|| {
            fail("K3 dispatcher received an unregistered D5 address-space identity")
        });
        (
            binding.cr3,
            binding.pid,
            binding.space as *mut AddressSpace,
            u8::try_from(binding.id).unwrap_or_else(|_| {
                fail("K3 address-space identity exceeds active-process encoding")
            }),
        )
    };
    if cr3 == 0
        || (active != 0 && space.is_null())
        || unsafe { cr3_switch::activate_cr3_value(cr3) }.is_err()
    {
        fail("K3 dispatcher could not activate incoming address space");
    }
    if crate::smp::cpu_local::set_current_kernel_stack(stack_top).is_err() {
        fail("K3 dispatcher could not install incoming per-CPU kernel stack");
    }
    let local = crate::smp::cpu_local::current();
    local.set_active_cr3(cr3);
    local.set_active_space(space as usize);
    local.set_active_process(active, pid);
    if active == 1 {
        K3_STACK_TOP_A.store(stack_top, Ordering::Release);
        K3_STACK_SWITCHES.fetch_add(1, Ordering::AcqRel);
    } else if active == 2 {
        K3_STACK_TOP_B.store(stack_top, Ordering::Release);
        K3_STACK_SWITCHES.fetch_add(1, Ordering::AcqRel);
    } else if active == 3 {
        K3_STACK_TOP_C.store(stack_top, Ordering::Release);
        K3_STACK_SWITCHES.fetch_add(1, Ordering::AcqRel);
    }
    if crate::smp::cpu_local::current().kernel_stack_top() != stack_top {
        fail("K3 per-CPU TSS.RSP0 and SYSCALL entry stack do not match incoming dispatcher stack");
    }
    // Active process identity is published in CpuLocal with the CR3 and address-space pointer.
}

fn k3_switch_complete(previous: Option<crate::thread::Handle>) {
    let Some(previous) = previous else { return };
    let state_guard = K3_RUNTIME_LOCK.lock();
    // Only a thread explicitly marked as exiting may be collected here. The callback runs on
    // the incoming thread's stack, after Scheduler::switch_complete cleared on_cpu for previous.
    let cpu = crate::smp::cpu_local::current_id() as usize;
    if cpu >= crate::smp::MAX_CPUS {
        fail("K3 switch-completion CPU is out of range");
    }
    let pending = unsafe { &mut (*K3_EXIT_PENDING.0.get())[cpu] };
    let Some((thread, process, status)) = *pending else {
        return;
    };
    if thread != previous {
        return;
    }
    let (processes, env) = unsafe { runtime_state(&state_guard) };
    // Capture the PID before collection: D5 releases a parentless process as soon as its last
    // thread is collected, after which the handle is stale.
    #[cfg(euk_k_service)]
    let reaped_pid = processes
        .pid(process)
        .unwrap_or_else(|_| fail("K-Service reaper cannot resolve the exiting D5 PID"));
    if processes
        .thread_exited_on(env, cpu as u32, process, thread, status)
        .is_err()
    {
        fail("K3 D5 thread-exit collection failed after architecture context switch");
    }
    #[cfg(euk_k_service)]
    {
        // K-Service observes exit only after D5 has collected the switched-out thread. At this
        // point the process is Zombie and its address space/thread teardown is complete.
        let table_ptr = K3_SERVICE_TABLE_PTR.load(Ordering::Acquire);
        if table_ptr.is_null() {
            fail("K-Service reaper has no published service table");
        }
        let table = unsafe { &mut *table_ptr };
        if let Some(service) = table.service_for_process(reaped_pid) {
            let exit_kind = match status {
                0 => ExitKind::Clean,
                -1 => ExitKind::Fault,
                _ => ExitKind::Crash,
            };
            if table
                .process_reaped(service, processes, exit_kind, crate::timer::CLOCK.ticks())
                .is_err()
            {
                fail("K-Service rejected the D5-confirmed process-reap event");
            }
        }
    }
    let remaining = K3_LIVE_PROCESSES.fetch_sub(1, Ordering::AcqRel);
    if remaining == 0 {
        fail("K3 live-process accounting underflow");
    }
    *pending = None;
    release_runtime_state(processes, env);
    drop(state_guard);
}

extern "sysv64" fn k3_first_run() {
    let previous = match k3_local_slot().with(|kernel| kernel.complete_switch_prev()) {
        Ok(previous) => previous,
        Err(_) => fail("K3 first-run switch completion failed"),
    };
    k3_switch_complete(previous);
    // Process threads keep IF clear until IRET enters ring 3 with validated user RFLAGS.
    // Only the idle thread enables interrupts in kernel mode; its loop holds no mutable process
    // environment borrow while the timer callback services D6 deadlines.
    let is_idle = k3_local_slot().with(|kernel| {
        kernel.sched().current().is_some() && kernel.sched().current() == kernel.sched().idle()
    });
    if is_idle {
        unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
    }
}

extern "sysv64" fn k3_thread_exit(status: i32) -> ! {
    unsafe { dispatch::exit_current(k3_local_slot(), status) }
}

extern "sysv64" fn k3_process_entry(_selector: u64) -> i32 {
    let cpu = crate::smp::cpu_local::current_id();
    let state_guard = K3_RUNTIME_LOCK.lock();
    let (processes, env) = unsafe { runtime_state(&state_guard) };
    // Resolve the launch frame from the scheduler's current thread and D5's authoritative
    // ownership table. A service launch must not depend on a fixture-specific A/B/C selector.
    let thread = env
        .scheduler
        .current()
        .unwrap_or_else(|| fail("K3 process trampoline has no current scheduler thread"));
    let owner = processes
        .owner_of_on(cpu, thread)
        .unwrap_or_else(|| fail("K3 process trampoline thread has no D5 process owner"));
    let launch = match processes.launch_info_on(cpu, thread) {
        Some(launch) if processes.pid(owner) == Ok(launch.pid) => launch,
        _ => fail("K3 process trampoline has no matching D5 launch frame"),
    };
    let frame = launch.frame;
    release_runtime_state(processes, env);
    drop(state_guard);
    match unsafe { enter_user(&frame) } {
        Ok(never) => match never {},
        Err(_) => fail("K3 process ring-3 entry rejected"),
    }
}

#[cfg(euk_k_service)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum K3ServiceThreadError {
    WrongCpu,
    AddressSpace,
    Priority,
    Scheduler(KThreadError),
}

/// Architecture adapter for the existing generic D5 ELF service launcher. The D5 slot determines
/// the scheduler address-space identity; D5 remains the owner of the process and its page tables.
#[cfg(euk_k_service)]
struct K3ServiceThreadFactory {
    scheduler: &'static K3Scheduler,
}

#[cfg(euk_k_service)]
impl ServiceThreadFactory for K3ServiceThreadFactory {
    type Error = K3ServiceThreadError;

    fn create_service_thread(
        &mut self,
        _service: ServiceId,
        process: ProcHandle,
    ) -> Result<crate::thread::Handle, Self::Error> {
        if crate::smp::cpu_local::current_id() != 0 {
            return Err(K3ServiceThreadError::WrongCpu);
        }
        let address_space = AddressSpaceRegistry::<4>::id_for_process_slot(process.index())
            .map_err(|_| K3ServiceThreadError::AddressSpace)?;
        let priority = Priority::new(4).map_err(|_| K3ServiceThreadError::Priority)?;
        self.scheduler
            .create_in_space(k3_entry(k3_process_entry), 0, priority, address_space)
            .map_err(K3ServiceThreadError::Scheduler)
    }

    fn discard_unowned_thread(&mut self, thread: crate::thread::Handle) {
        if self.scheduler.reap(thread).is_err() {
            fail("K3 could not discard an unattached service thread");
        }
    }
}

/// Minimal D5 environment used only while the opt-in live service launcher constructs a
/// process. The full K3ProcessEnv is published after both fixture processes and D6 handles exist.
#[cfg(euk_k_service)]
struct K3ServiceLaunchEnv<'a> {
    physical: &'a mut dyn PhysMem,
    frames: &'a mut dyn FrameAlloc,
    scheduler: &'static K3Scheduler,
}

#[cfg(euk_k_service)]
impl ProcessEnv for K3ServiceLaunchEnv<'_> {
    fn phys(&mut self) -> (&mut dyn PhysMem, &mut dyn FrameAlloc) {
        (&mut *self.physical, &mut *self.frames)
    }

    fn current_thread(&self) -> Option<crate::thread::Handle> {
        self.scheduler.current()
    }

    fn active_cr3(&self) -> u64 {
        crate::smp::cpu_local::current().active_cr3()
    }

    fn kill_thread(&mut self, thread: crate::thread::Handle, status: i32) -> Result<(), EnvError> {
        self.scheduler
            .kill(thread, status)
            .map_err(|error| match error {
                ThreadError::Stale => EnvError::Gone,
                _ => EnvError::Failed,
            })
    }

    fn reap_thread(&mut self, thread: crate::thread::Handle) -> Result<(), EnvError> {
        self.scheduler
            .reap(thread)
            .map(|_| ())
            .map_err(|error| match error {
                KThreadError::Thread(ThreadError::Stale) => EnvError::Gone,
                KThreadError::Thread(ThreadError::StillOnCpu) => EnvError::StillOnCpu,
                _ => EnvError::Failed,
            })
    }

    fn free_tls(&mut self, _key: u64) -> Result<(), EnvError> {
        Ok(())
    }
}

extern "sysv64" fn k3_ap_idle_entry(cpu: u64) -> i32 {
    if crate::smp::cpu_local::current_id() as u64 != cpu {
        fail("K3 AP idle thread ran on the wrong CPU");
    }
    K3_AP_SCHEDULERS_ONLINE.fetch_add(1, Ordering::AcqRel);
    let local = crate::smp::cpu_local::current();
    loop {
        if unsafe { dispatch::preempt_point_irqsafe(k3_local_slot()) }.is_err() {
            fail("K3 AP idle scheduler preemption point failed");
        }
        // Close the check-to-HLT race: with IF clear, either observe a queued reschedule or
        // execute STI;HLT so an IPI arriving after the check remains pending and wakes HLT.
        unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
        if local.need_resched.load(Ordering::Acquire) {
            unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
            continue;
        }
        // SAFETY: the AP idle thread owns its CPU-local stack/TSS and retains no process borrow.
        unsafe { core::arch::asm!("sti", "hlt", options(nomem, nostack)) };
    }
}

/// AP bootstrap waits until the BSP has installed every per-CPU KernelSlot and published K3 state.
pub fn ap_enter(cpu: u32) -> ! {
    if crate::smp::cpu_local::current_id() != cpu {
        fail("K3 AP bootstrap CPU identity mismatch");
    }
    // Keep AP interrupts live while the BSP builds the cluster; the SMP bootstrap may still
    // need this CPU to acknowledge TLB-shootdown IPIs before K3 runtime publication.
    unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
    while !K3_CLUSTER_READY.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
    if cpu as usize >= crate::smp::MAX_CPUS {
        fail("K3 AP bootstrap CPU index is out of range");
    }
    // dispatch::reschedule requires IF clear for the complete context-switch window.
    unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
    let mut msr = unsafe { HwUserMsr::new() };
    let percpu = crate::smp::cpu_local::current() as *const _ as u64;
    if program_syscall(&mut msr, syscall_entry_address(), percpu).is_err() {
        fail("K3 AP per-CPU SYSCALL MSR setup");
    }
    if unsafe { dispatch::reschedule(k3_local_slot()) }.is_err() {
        fail("K3 AP initial dispatcher context switch failed");
    }
    fail("K3 AP bootstrap context unexpectedly resumed after entering its idle scheduler")
}

extern "sysv64" fn k3_idle(_: u64) -> i32 {
    k3_require_bsp();
    loop {
        // Switch-completion callbacks publish process teardown without borrowing the table.
        if K3_LIVE_PROCESSES.load(Ordering::Acquire) == 0 {
            // Stop timer delivery before borrowing the mutable process environment for final
            // invariants and cleanup. This idle thread is the only remaining execution context.
            let _interrupts_were_enabled = k3_irq_save();
            let state_guard = K3_RUNTIME_LOCK.lock();
            let (processes, env) = unsafe { runtime_state(&state_guard) };
            if processes.live() != 0 {
                fail("K3 process count changed during finalization");
            }
            let stack_a = K3_STACK_TOP_A.load(Ordering::Acquire);
            let stack_b = K3_STACK_TOP_B.load(Ordering::Acquire);
            let stack_c = K3_STACK_TOP_C.load(Ordering::Acquire);
            let ap_process_expected = PID_C.load(Ordering::Acquire) != 0;
            if stack_a == 0
                || stack_b == 0
                || stack_a == stack_b
                || K3_STACK_SWITCHES.load(Ordering::Acquire)
                    < if ap_process_expected { 5 } else { 4 }
                || (ap_process_expected
                    && (stack_c == 0
                        || stack_c == stack_a
                        || stack_c == stack_b
                        || !K3_AP_USER_WRITE_SEEN.load(Ordering::Acquire)))
            {
                fail("K3 did not switch between distinct per-CPU process kernel stacks");
            }
            if env.scheduler.check_invariants().is_err()
                || k3_local_slot().with(|kernel| kernel.check_accounting().is_err())
            {
                fail("K3 final scheduler/stack accounting invariant failed");
            }
            stop_k3_timer();
            let local = crate::smp::cpu_local::current();
            local.set_active_space(0);
            local.set_active_process(0, 0);
            local.set_active_cr3(0);
            PROCESS_TABLE_PTR.store(core::ptr::null_mut(), Ordering::Release);
            PROCESS_ENV_PTR.store(core::ptr::null_mut(), Ordering::Release);
            crate::serial("EUK: K3 per-process kernel stacks distinct and switched ok\n");
            crate::serial("EUK: K3 per-process kernel stacks switched and reclaimed\n");
            crate::serial("EUK: K3 D5 ProcessTable exit/reap/reclaim ok\n");
            crate::serial("EUK: K3 dual-process CR3 handoff and isolation ok\n");
            crate::finish(true);
        }
        // Idle is the preemption point: timer ticks wake timed IPC waiters and sleepers, then
        // this loop schedules them on their own kernel stacks.
        if unsafe { dispatch::preempt_point_irqsafe(k3_local_slot()) }.is_err() {
            fail("K3 idle preemption point failed");
        }
        core::hint::spin_loop();
    }
}

const K3_TIMER_OWNER: crate::irq::Owner = match crate::irq::Owner::new(0x4B33_0002) {
    Some(owner) => owner,
    None => panic!("invalid K3 timer owner"),
};

fn k3_timer_irq(_vector: u8, _cookie: usize) -> crate::irq::HandlerResult {
    k3_require_bsp();
    let state_guard = K3_RUNTIME_LOCK.lock();
    crate::timer::CLOCK.tick();
    // The PIT remains BSP-owned; timer-side D6 access shares the runtime ticket with syscall-side
    // process/IPC/synchronization access while AP kernel schedulers run independently.
    let _ = dispatch::tick(k3_local_slot());
    let sync_ptr = K3_SYNC_STORAGE.0.get();
    let ipc_ptr = K3_IPC_STORAGE.0.get();
    let expired = K3_SCHEDULER.with(|sched| {
        // SAFETY: KernelSlot has masked local interrupts and serialized the timer's access
        // against every syscall-side D6 operation before these mutable references are formed.
        let sync = unsafe { &mut *sync_ptr };
        let ipc = unsafe { &mut *ipc_ptr };
        let mut ipc_env = IpcEnv { sched, sync };
        ipc.expire_timeouts(&mut ipc_env)
    });
    if expired.is_err() {
        fail("K3 timer could not expire D6 IPC deadlines");
    }
    drop(state_guard);
    crate::irq::HandlerResult::Handled
}

fn install_k3_timer() {
    if !crate::CONTROLLER_READY.load(Ordering::Acquire) {
        fail("K3 timer requires the initialized C3 PIC/IRQ controller");
    }
    use crate::timer::TimerSource;
    let mut pit = crate::pit::Pit::new(unsafe { crate::pic::HwPorts::new() });
    let rate = match pit.start_periodic(100) {
        Ok(rate) => rate,
        Err(_) => fail("K3 PIT timer start"),
    };
    if crate::timer::CLOCK.configure(rate).is_err() {
        fail("K3 timer clock configuration");
    }
    crate::timer::CLOCK.reset();
    if crate::irq::IRQS
        .register(crate::irq::LEGACY_BASE, K3_TIMER_OWNER, k3_timer_irq, 0)
        .is_err()
    {
        fail("K3 timer IRQ registration");
    }
    if crate::with_pic(|pic| pic.unmask_irq(0)).is_err() {
        fail("K3 timer IRQ unmask");
    }
    crate::serial("EUK: K3 PIT timer connected to scheduler and D6 IPC timeouts\n");
}

fn stop_k3_timer() {
    use crate::timer::TimerSource;
    if crate::with_pic(|pic| pic.mask_irq(0)).is_err() {
        fail("K3 timer IRQ mask during shutdown");
    }
    let mut pit = crate::pit::Pit::new(unsafe { crate::pic::HwPorts::new() });
    pit.stop();
    if crate::irq::IRQS
        .deregister(crate::irq::LEGACY_BASE, K3_TIMER_OWNER)
        .is_err()
    {
        fail("K3 timer IRQ deregistration");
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
    let read = PhysAddr::new(address).and_then(|address| physical.read_bytes(address, &mut bytes));
    if read.is_err() {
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

fn user_write(frame: &mut TrapFrame, expected: &[u8], report: bool) -> i64 {
    let len = frame.rsi;
    if len == 0 {
        return 0;
    }
    if len > 64 {
        return SyscallError::Inval as i64;
    }
    let pointer = crate::smp::cpu_local::current().active_space() as *mut AddressSpace;
    if pointer.is_null() {
        fail("user write without an active D5 address space");
    }
    // SAFETY: all process address spaces are pinned in run() and remain alive until the
    // non-returning runtime finishes. K3_RUNTIME_LOCK serializes shared process metadata while
    // each CPU copies only from its own active address space.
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
    if report {
        crate::serial("EUK: K3 user write syscall accepted: ");
        crate::serial(core::str::from_utf8(&buffer[..len as usize]).unwrap_or("invalid UTF-8"));
        crate::serial("\n");
    } else {
        K3_AP_USER_WRITE_SEEN.store(true, Ordering::Release);
    }
    len as i64
}

fn syscall_handler(frame: &mut TrapFrame) {
    let cpu = crate::smp::cpu_local::current_id();
    let state_guard = K3_RUNTIME_LOCK.lock();
    let active = crate::smp::cpu_local::current().active_process();
    if active != 1 && active != 2 && active != 3 {
        fail("syscall before K3 runtime activation");
    }
    match active {
        1 => match frame.rax {
            n if n == Sysno::Exit as u64 => {
                require_stage(&STAGE_A, 7, 8, "surviving process A exit out of order");
                if frame.rdi != 0 {
                    fail("surviving process A returned a nonzero exit status");
                }
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = match env.scheduler.current() {
                    Some(thread) => thread,
                    None => fail("surviving process A has no current scheduler thread"),
                };
                let handle_a = match processes.owner_of_on(cpu, current) {
                    Some(handle) => handle,
                    None => fail("surviving process A ownership missing at exit"),
                };
                let handle_b = match env.faulted_handle_b.take() {
                    Some(handle) => handle,
                    None => fail("surviving process A has no deferred process-B reap record"),
                };
                let (reaped_pid, reaped_status) = match processes.wait_child(handle_a, handle_b) {
                    Ok(result) => result,
                    Err(_) => fail("surviving process A could not reap zombie process B"),
                };
                if reaped_pid.0 != PID_B.load(Ordering::Acquire)
                    || reaped_status != ExitStatus::Code(-1)
                {
                    fail("deferred process-B exit status or reclamation failed");
                }
                #[cfg(euk_k_service)]
                {
                    let table_ptr = K3_SERVICE_TABLE_PTR.load(Ordering::Acquire);
                    if table_ptr.is_null() {
                        fail("K-Service reaper table disappeared before parent reap");
                    }
                    let table = unsafe { &mut *table_ptr };
                    let service = table
                        .service_for_process(Pid(reaped_pid.0))
                        .unwrap_or_else(|| fail("K-Service lost the reaped EchoService identity"));
                    if table.state(service) != Ok(ServiceState::Failed) {
                        fail("K-Service did not publish the faulted service's terminal state");
                    }
                }
                if let Some(handle_c) = env.handle_c.take() {
                    let (pid_c, status_c) = match processes.wait_child(handle_a, handle_c) {
                        Ok(result) => result,
                        Err(_) => fail("surviving process A could not reap AP process C"),
                    };
                    if pid_c.0 != PID_C.load(Ordering::Acquire)
                        || status_c != ExitStatus::Code(0)
                        || !K3_AP_USER_WRITE_SEEN.load(Ordering::Acquire)
                    {
                        fail("AP ring-3 process exit, output or parent wait status failed");
                    }
                }
                if processes.live() != 1 || env.scheduler.check_invariants().is_err() {
                    fail(
                        "deferred process-B exit status, reclamation or scheduler invariant failed",
                    );
                }
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("surviving process A identity invalid after process-B reap");
                }
                let pid_a = Pid(PID_A.load(Ordering::Acquire));
                let cleanup = env.with_ipc(|ipc, ipc_env| {
                    (ipc.destroy_process(ipc_env, pid_a), ipc.check_invariants())
                });
                let (live_sync, waiting_sync) = env.sync_counts();
                if cleanup.0.is_err() || cleanup.1.is_err() || live_sync != 0 || waiting_sync != 0 {
                    fail("D6 surviving process A IPC cleanup/invariants failed");
                }
                if processes.exit(env, handle_a, ExitStatus::Code(0)).is_err() {
                    fail("surviving process A exit transition failed");
                }
                unsafe {
                    let cpu = crate::smp::cpu_local::current_id() as usize;
                    if cpu >= crate::smp::MAX_CPUS {
                        fail("K3 process A exit CPU is out of range");
                    }
                    (*K3_EXIT_PENDING.0.get())[cpu] = Some((current, handle_a, 0));
                }
                crate::serial("EUK: K3 process B deferred reap/reclaim completed\n");
                crate::serial("EUK: K3 user fault isolated; surviving process A resumed\n");
                // Release process-state borrows before the incoming stack performs D5 collection.
                release_runtime_state(processes, env);
                drop(state_guard);
                unsafe { dispatch::exit_current(k3_local_slot(), 0) }
            }
            n if n == Sysno::GetPid as u64 => {
                require_stage(&STAGE_A, 0, 1, "process A getpid out of order");
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("scheduler has no process A thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("D5 scheduler identity does not match process A");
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
                    let result = user_write(frame, b"process-A", true);
                    if result != b"process-A".len() as i64 {
                        fail("process A user write length mismatch");
                    }
                    frame.rax = result as u64;
                } else if stage == 3 {
                    require_stage(&STAGE_A, 3, 4, "process A invalid write out of order");
                    let result = user_write(frame, b"process-A", true);
                    if result != SyscallError::Fault as i64 {
                        fail("process A invalid user pointer was not rejected");
                    }
                    frame.rax = result as u64;
                    crate::serial("EUK: K3 process A invalid user pointer rejected\n");
                } else {
                    fail("process A unexpected write syscall");
                }
            }
            n if n == Sysno::SleepTicks as u64 => {
                if STAGE_A.load(Ordering::Acquire) != 4 {
                    fail("process A timer sleep out of order");
                }
                let ticks = frame.rdi;
                if ticks == 0 || ticks > MAX_SLEEP_TICKS {
                    frame.rax = SyscallError::Inval as i64 as u64;
                    return;
                }
                let (_, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process A timer sleep has no current thread"));
                release_process_env(env);
                drop(state_guard);
                // Do not retain a mutable process environment borrow while the idle timer handler
                // and process B run on their own stacks.
                if !matches!(
                    unsafe { dispatch::sleep_current(k3_local_slot(), ticks) },
                    Ok(SleepOutcome::Sleeping)
                ) {
                    fail("process A did not enter the scheduler timed-sleep state");
                }
                let state_guard = K3_RUNTIME_LOCK.lock();
                let (_, env) = unsafe { runtime_state(&state_guard) };
                if crate::smp::cpu_local::current().active_process() != 1
                    || env.scheduler.current() != Some(current)
                {
                    fail("process A timer sleep resumed on the wrong thread");
                }
                release_process_env(env);
                drop(state_guard);
                frame.rax = 0;
                crate::serial("EUK: K3 process A resumed after timed scheduler sleep\n");
            }
            n if n == Sysno::IpcReceive as u64 => {
                require_stage(
                    &STAGE_A,
                    6,
                    7,
                    "process A EchoService response receive out of order",
                );
                if frame.rdi != USER_IPC_VA || frame.rsi == 0 || frame.rsi > MAX_PAYLOAD as u64 {
                    frame.rax = SyscallError::Fault as i64 as u64;
                    return;
                }
                let receiver = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("EchoService client has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(receiver.0)
                {
                    fail("EchoService response receiver does not own the current D5 thread");
                }
                let endpoint = env.ipc_handle_a;
                let message = env.with_ipc(|ipc, ipc_env| ipc.receive(ipc_env, receiver, endpoint));
                let message = match message {
                    Ok(message) => message,
                    Err(_) => fail("ring-3 EchoService response was not queued for its client"),
                };
                let expected_sender = K3IpcRuntime::owner_for(Pid(PID_B.load(Ordering::Acquire)))
                    .unwrap_or_else(|_| fail("EchoService server PID cannot become a D6 owner"));
                if message.sender != expected_sender
                    || message.kind != MsgKind::Response
                    || message.tag != 0xECA0
                    || message.payload().len() > frame.rsi as usize
                    || message.payload() != b"echo:process-A"
                {
                    fail("ring-3 EchoService response identity, kind, tag or payload mismatch");
                }
                let space_ptr =
                    crate::smp::cpu_local::current().active_space() as *mut AddressSpace;
                if space_ptr.is_null()
                    || unsafe { &*space_ptr }
                        .copy_to_user(&mut DirectPhys, frame.rdi, message.payload())
                        .is_err()
                {
                    fail("EchoService response copy_to_user failed");
                }
                frame.rax = message.payload().len() as u64;
                frame.rdx = message.tag;
                crate::serial("EUK: K-SERVICE ring-3 EchoService request/response completed\n");
            }
            n if n == Sysno::IpcSend as u64 => {
                require_stage(&STAGE_A, 4, 5, "process A IPC send out of order");
                let len = frame.rsi as usize;
                if len == 0 || len > MAX_PAYLOAD || frame.rsi > MAX_PAYLOAD as u64 {
                    fail("process A IPC payload length rejected");
                }
                let space_ptr =
                    crate::smp::cpu_local::current().active_space() as *mut AddressSpace;
                if space_ptr.is_null() {
                    fail("process A IPC send has no active address space");
                }
                let mut payload = [0u8; MAX_PAYLOAD];
                // SAFETY: the CpuLocal active-space pointer is switched with the current D5 thread and remains pinned.
                if unsafe { &*space_ptr }
                    .copy_from_user(&DirectPhys, frame.rdi, &mut payload[..len])
                    .is_err()
                {
                    fail("process A IPC copy_from_user rejected its message");
                }
                let sender = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("K3 IPC send has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("K3 IPC sender does not own the current D5 thread");
                }
                let owner = K3IpcRuntime::owner_for(sender)
                    .unwrap_or_else(|_| fail("K3 IPC sender PID cannot become D6 owner"));
                let transfer = [TransferRequest {
                    handle: env.transfer_handle_a.raw(),
                    rights: Rights::RECV,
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
                let endpoint = env.ipc_handle_a;
                let sent = env.with_ipc(|ipc, ipc_env| {
                    ipc.send_wire(ipc_env, sender, endpoint, &wire[..wire_len])
                });
                if sent.is_err() {
                    fail("process A D6 IPC send/capability staging failed");
                }
                frame.rax = len as u64;
                crate::serial("EUK: K3 live IPC request sent with moved capability\n");
            }
            n if n == Sysno::IpcSendHandle as u64 => {
                let len = frame.rsi as usize;
                if len == 0 || len > MAX_PAYLOAD || frame.rsi > MAX_PAYLOAD as u64 {
                    frame.rax = SyscallError::Inval as i64 as u64;
                    return;
                }
                let raw = match u32::try_from(frame.r10) {
                    Ok(raw) if raw != 0 => raw,
                    _ => {
                        frame.rax = SyscallError::Inval as i64 as u64;
                        return;
                    }
                };
                let space_ptr =
                    crate::smp::cpu_local::current().active_space() as *mut AddressSpace;
                if space_ptr.is_null() {
                    fail("process A explicit-handle IPC send has no active address space");
                }
                let mut payload = [0u8; MAX_PAYLOAD];
                // SAFETY: the CpuLocal active-space pointer is switched with the current D5 thread and remains pinned.
                if unsafe { &*space_ptr }
                    .copy_from_user(&DirectPhys, frame.rdi, &mut payload[..len])
                    .is_err()
                {
                    frame.rax = SyscallError::Fault as i64 as u64;
                    return;
                }
                let sender = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("K3 IPC probe has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("K3 explicit-handle IPC caller does not own the current D5 thread");
                }
                let owner = K3IpcRuntime::owner_for(sender)
                    .unwrap_or_else(|_| fail("K3 IPC probe PID cannot become D6 owner"));
                let probe = match Message::new(
                    owner,
                    MsgKind::Data,
                    MsgFlags::NONE,
                    frame.rdx,
                    &payload[..len],
                ) {
                    Ok(message) => message,
                    Err(_) => fail("K3 IPC authorization probe message construction failed"),
                };
                let mut probe_wire = [0u8; MAX_WIRE_LEN];
                let probe_len = match probe.encode(&mut probe_wire) {
                    Ok(len) => len,
                    Err(_) => fail("K3 IPC authorization probe encoding failed"),
                };
                let denied = env.with_ipc(|ipc, ipc_env| {
                    ipc.send_wire(
                        ipc_env,
                        sender,
                        IpcHandle::from_raw(raw),
                        &probe_wire[..probe_len],
                    )
                });
                match denied {
                    Err(IpcError::RightsDenied) => {
                        frame.rax = SyscallError::Perm as i64 as u64;
                        crate::serial(
                            "EUK: K3 unauthorized IPC SEND denied by capability rights\\n",
                        );
                        return;
                    }
                    Err(_) => {
                        fail("K3 IPC explicit-handle authorization returned an unexpected error")
                    }
                    Ok(_) => fail("K3 IPC unauthorized SEND unexpectedly succeeded"),
                }
            }
            n if n == Sysno::IpcReceiveGrant as u64 => {
                if STAGE_A.load(Ordering::Acquire) != 4 {
                    fail("process A CANCEL grant receive out of order");
                }
                let receiver = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env.scheduler.current().unwrap_or_else(|| {
                    fail("process A CANCEL grant receive has no current thread")
                });
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(receiver.0)
                {
                    fail("CANCEL grant receiver is not process A");
                }
                let endpoint = env.ipc_handle_a;
                let received = env.with_ipc(|ipc, ipc_env| {
                    ipc.receive_blocking(ipc_env, IpcContext::THREAD, receiver, endpoint, None)
                });
                let message = match received {
                    Ok(RecvStatus::Message(message)) => message,
                    _ => fail("process A did not receive B's queued CANCEL capability grant"),
                };
                let sender = K3IpcRuntime::owner_for(Pid(PID_B.load(Ordering::Acquire)))
                    .unwrap_or_else(|_| {
                        fail("process B PID cannot become D6 owner for CANCEL grant")
                    });
                if message.sender != sender
                    || message.tag != 0xCA11
                    || message.payload() != b"cancel-cap"
                    || message.transfer_count() != 1
                {
                    fail("process B CANCEL capability grant message metadata invalid");
                }
                let cancel_handle = IpcHandle::from_raw(message.transfers()[0].handle);
                if env.with_ipc(|ipc, _| ipc.rights_of(receiver, cancel_handle))
                    != Ok(Rights::CANCEL)
                {
                    fail("process A did not receive exactly the CANCEL right");
                }
                frame.rax = cancel_handle.raw() as u64;
                crate::serial("EUK: K3 IPC CANCEL capability received by process A\n");
            }
            n if n == Sysno::IpcCancel as u64 => {
                if STAGE_A.load(Ordering::Acquire) != 4 {
                    fail("process A IPC cancellation out of order");
                }
                let raw = match u32::try_from(frame.rdi) {
                    Ok(raw) if raw != 0 => raw,
                    _ => {
                        frame.rax = SyscallError::Inval as i64 as u64;
                        return;
                    }
                };
                let sender = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process A IPC cancellation has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("IPC cancellation caller is not process A");
                }
                let result = env.with_ipc(|ipc, ipc_env| {
                    ipc.cancel_endpoint(ipc_env, sender, IpcHandle::from_raw(raw))
                });
                match result {
                    Err(IpcError::RightsDenied) => {
                        frame.rax = SyscallError::Perm as i64 as u64;
                        crate::serial(
                            "EUK: K3 unauthorized IPC CANCEL denied by capability rights\n",
                        );
                        return;
                    }
                    Err(_) => {
                        frame.rax = SyscallError::BadF as i64 as u64;
                        crate::serial("EUK: K3 stale IPC capability rejected after close\n");
                        return;
                    }
                    Ok(1) => {
                        frame.rax = 0;
                        crate::serial("EUK: K3 live IPC cancellation woke blocked receiver\n");
                    }
                    Ok(_) => fail("K3 IPC cancellation did not wake exactly one blocked receiver"),
                }
            }
            n if n == Sysno::IpcClose as u64 => {
                if STAGE_A.load(Ordering::Acquire) != 4 {
                    fail("process A IPC capability close out of order");
                }
                let raw = match u32::try_from(frame.rdi) {
                    Ok(raw) if raw != 0 => raw,
                    _ => {
                        frame.rax = SyscallError::Inval as i64 as u64;
                        return;
                    }
                };
                let sender = Pid(PID_A.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env.scheduler.current().unwrap_or_else(|| {
                    fail("process A IPC capability close has no current thread")
                });
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("IPC capability close caller is not process A");
                }
                match env.with_ipc(|ipc, ipc_env| {
                    ipc.close_handle(ipc_env, sender, IpcHandle::from_raw(raw))
                }) {
                    Ok(()) => {
                        frame.rax = 0;
                        crate::serial("EUK: K3 live IPC capability handle closed and revoked\n");
                    }
                    Err(_) => {
                        frame.rax = SyscallError::BadF as i64 as u64;
                        crate::serial("EUK: K3 IPC capability close rejected invalid handle\n");
                    }
                }
            }
            n if n == Sysno::Yield as u64 => {
                require_stage(&STAGE_A, 5, 6, "process A completion out of order");
                if frame.rdi != PROCESS_A_MAGIC
                    || read_word(&DirectPhys, DATA_PA_A.load(Ordering::Acquire)) != PROCESS_A_ARG
                {
                    fail("process A private data or syscall result was corrupted");
                }
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process A yield has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_A.load(Ordering::Acquire))
                {
                    fail("scheduler current thread is not process A");
                }
                crate::serial(
                    "EUK: K3 process A blocks on IPC handoff using its own kernel stack\n",
                );
                release_runtime_state(processes, env);
                drop(state_guard);
                // SAFETY: the syscall handler runs in thread context with IF masked by entry.
                if unsafe {
                    dispatch::block_current(k3_local_slot(), BlockReason::Event(K3_HANDOFF_EVENT))
                } != Ok(BlockOutcome::Blocked)
                {
                    fail("dispatcher failed to block process A at IPC handoff");
                }
                let state_guard = K3_RUNTIME_LOCK.lock();
                let (_, env) = unsafe { runtime_state(&state_guard) };
                if crate::smp::cpu_local::current().active_process() != 1
                    || env.scheduler.current() != Some(current)
                {
                    fail("process A did not resume on its own kernel stack after process B fault");
                }
                release_process_env(env);
                drop(state_guard);
                frame.rax = 0;
            }
            _ => fail("unexpected syscall from process A"),
        },
        2 => match frame.rax {
            n if n == Sysno::IpcSendGrant as u64 => {
                if STAGE_B.load(Ordering::Acquire) != 0 {
                    fail("process B CANCEL grant send out of order");
                }
                let sender = Pid(PID_B.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process B CANCEL grant send has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("CANCEL grant sender is not process B");
                }
                let endpoint = env.ipc_handle_b;
                let transfer_handle = match env.with_ipc(|ipc, _| {
                    ipc.duplicate_handle(sender, endpoint, Rights::CANCEL.union(Rights::TRANSFER))
                }) {
                    Ok(handle) => handle,
                    Err(_) => fail("process B could not derive a transferable CANCEL capability"),
                };
                let owner = K3IpcRuntime::owner_for(sender).unwrap_or_else(|_| {
                    fail("process B PID cannot become D6 owner for CANCEL grant")
                });
                let transfer = [TransferRequest {
                    handle: transfer_handle.raw(),
                    rights: Rights::CANCEL,
                }];
                let message =
                    match Message::new(owner, MsgKind::Data, MsgFlags::NONE, 0xCA11, b"cancel-cap")
                        .and_then(|message| message.with_transfers(&transfer))
                        .and_then(Message::with_move)
                    {
                        Ok(message) => message,
                        Err(_) => fail("process B CANCEL grant message construction failed"),
                    };
                let mut wire = [0u8; MAX_WIRE_LEN];
                let wire_len = match message.encode(&mut wire) {
                    Ok(len) => len,
                    Err(_) => fail("process B CANCEL grant wire encoding failed"),
                };
                if env
                    .with_ipc(|ipc, ipc_env| {
                        ipc.send_wire(ipc_env, sender, endpoint, &wire[..wire_len])
                    })
                    .is_err()
                {
                    fail("process B could not transfer CANCEL authority to process A");
                }
                frame.rax = 1;
                crate::serial("EUK: K3 process B transferred CANCEL capability to process A\n");
            }
            n if n == Sysno::IpcSend as u64 => {
                require_stage(
                    &STAGE_B,
                    5,
                    6,
                    "ring-3 EchoService response send out of order",
                );
                let len = frame.rsi as usize;
                if len == 0 || len > MAX_PAYLOAD || frame.rsi > MAX_PAYLOAD as u64 {
                    frame.rax = SyscallError::Inval as i64 as u64;
                    return;
                }
                let space_ptr =
                    crate::smp::cpu_local::current().active_space() as *mut AddressSpace;
                if space_ptr.is_null() {
                    fail("EchoService response has no active address space");
                }
                let mut payload = [0u8; MAX_PAYLOAD];
                if unsafe { &*space_ptr }
                    .copy_from_user(&DirectPhys, frame.rdi, &mut payload[..len])
                    .is_err()
                {
                    frame.rax = SyscallError::Fault as i64 as u64;
                    return;
                }
                let sender = Pid(PID_B.load(Ordering::Acquire));
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("EchoService send has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(sender.0)
                {
                    fail("EchoService sender does not own the current D5 thread");
                }
                let owner = K3IpcRuntime::owner_for(sender)
                    .unwrap_or_else(|_| fail("EchoService PID cannot become D6 owner"));
                let message = Message::new(
                    owner,
                    MsgKind::Response,
                    MsgFlags::NONE,
                    frame.rdx,
                    &payload[..len],
                )
                .unwrap_or_else(|_| fail("EchoService response message construction failed"));
                let mut wire = [0u8; MAX_WIRE_LEN];
                let wire_len = message
                    .encode(&mut wire)
                    .unwrap_or_else(|_| fail("EchoService response wire encoding failed"));
                let endpoint = env.ipc_handle_b;
                if env
                    .with_ipc(|ipc, ipc_env| {
                        ipc.send_wire(ipc_env, sender, endpoint, &wire[..wire_len])
                    })
                    .is_err()
                {
                    fail("ring-3 EchoService D6 response delivery failed");
                }
                frame.rax = len as u64;
                crate::serial("EUK: K-SERVICE EchoService sent D6 Response from ring 3\n");
            }
            n if n == Sysno::IpcReceiveTimed as u64 => {
                if frame.rdi != USER_IPC_VA {
                    frame.rax = SyscallError::Fault as i64 as u64;
                    return;
                }
                if frame.rsi == 0 || frame.rsi > MAX_PAYLOAD as u64 {
                    frame.rax = SyscallError::Inval as i64 as u64;
                    return;
                }
                if STAGE_B.load(Ordering::Acquire) != 0 {
                    fail("process B timed IPC receive out of order");
                }
                let timeout = frame.r10;
                if timeout == 0 || timeout > MAX_SLEEP_TICKS {
                    frame.rax = SyscallError::Inval as i64 as u64;
                    return;
                }
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process B timed IPC receive has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("scheduler current thread is not process B during timed IPC receive");
                }
                let receiver = Pid(PID_B.load(Ordering::Acquire));
                let endpoint = env.ipc_handle_b;
                let blocked = env.with_ipc(|ipc, ipc_env| {
                    ipc.receive_blocking(
                        ipc_env,
                        IpcContext::THREAD,
                        receiver,
                        endpoint,
                        Some(timeout),
                    )
                });
                if !matches!(blocked, Ok(RecvStatus::Blocked)) {
                    fail("process B timed D6 IPC receive did not block");
                }
                crate::serial("EUK: K3 timed D6 IPC receive blocked on B's private kernel stack\n");
                release_runtime_state(processes, env);
                drop(state_guard);
                // A blocked syscall continuation must not keep mutable process-state borrows
                // while the timer IRQ and idle scheduler wake the timed receiver.
                if unsafe { dispatch::reschedule(k3_local_slot()) }.is_err() {
                    fail("K3 dispatcher failed to schedule away from timed IPC receiver");
                }
                let state_guard = K3_RUNTIME_LOCK.lock();
                let (_, env) = unsafe { runtime_state(&state_guard) };
                if crate::smp::cpu_local::current().active_process() != 2
                    || env.scheduler.current() != Some(current)
                {
                    fail("process B timed IPC receive resumed on the wrong process/kernel stack");
                }
                let resumed = env.with_ipc(|ipc, ipc_env| {
                    ipc.receive_resume(ipc_env, IpcContext::THREAD, receiver, endpoint)
                });
                match resumed {
                    Err(IpcError::TimedOut) => {
                        frame.rax = SyscallError::TimedOut as i64 as u64;
                        crate::serial(
                            "EUK: K3 process B timed IPC receive expired on timer tick\n",
                        );
                    }
                    _ => fail("K3 D6 timed receive did not resume with TimedOut"),
                }
            }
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
                let (status, current, endpoint, receiver) = {
                    let (processes, env) = unsafe { runtime_state(&state_guard) };
                    let current = env
                        .scheduler
                        .current()
                        .unwrap_or_else(|| fail("process B IPC receive has no current thread"));
                    if processes
                        .live_owner_identity_on(cpu, current)
                        .map(|identity| identity.0)
                        != Some(PID_B.load(Ordering::Acquire))
                    {
                        fail("scheduler current thread is not process B");
                    }
                    let endpoint = env.ipc_handle_b;
                    let receiver = Pid(PID_B.load(Ordering::Acquire));
                    let status = env.with_ipc(|ipc, ipc_env| {
                        ipc.receive_blocking(ipc_env, IpcContext::THREAD, receiver, endpoint, None)
                    });
                    release_runtime_state(processes, env);
                    (status, current, endpoint, receiver)
                };
                drop(state_guard);
                // The peer may have queued the request before B reaches this syscall. In that
                // case D6 correctly returns the message immediately; only an empty queue creates
                // a wait record and requires a scheduler handoff/resume.
                let message = match status {
                    Ok(RecvStatus::Message(message)) => message,
                    Ok(RecvStatus::Blocked) => {
                        crate::serial(
                            "EUK: K3 D6 IPC receive blocked on B's private kernel stack\n",
                        );
                        // D6 blocked B in the sole Scheduler; no process-state borrow or runtime
                        // ticket is retained while A runs and later wakes it.
                        if unsafe { dispatch::reschedule(k3_local_slot()) }.is_err() {
                            fail("K3 dispatcher failed to switch away from blocked process B");
                        }
                        let state_guard = K3_RUNTIME_LOCK.lock();
                        let (_, env) = unsafe { runtime_state(&state_guard) };
                        if crate::smp::cpu_local::current().active_process() != 2
                            || env.scheduler.current() != Some(current)
                        {
                            fail("process B resumed on the wrong process/kernel stack");
                        }
                        let received = env.with_ipc(|ipc, ipc_env| {
                            ipc.receive_resume(ipc_env, IpcContext::THREAD, receiver, endpoint)
                        });
                        release_process_env(env);
                        drop(state_guard);
                        match received {
                            Err(IpcError::Cancelled) => {
                                frame.rax = SyscallError::Cancelled as i64 as u64;
                                crate::serial(
                                    "EUK: K3 live IPC cancellation woke blocked receiver\n",
                                );
                                return;
                            }
                            Ok(RecvStatus::Message(message)) => message,
                            _ => fail("D6 IPC receive_resume did not deliver the pending message"),
                        }
                    }
                    Err(_) => fail("process B D6 IPC receive failed"),
                };
                let state_guard = K3_RUNTIME_LOCK.lock();
                let (_, env) = unsafe { runtime_state(&state_guard) };
                let expected_sender = K3IpcRuntime::owner_for(Pid(PID_A.load(Ordering::Acquire)))
                    .unwrap_or_else(|_| fail("K3 IPC process A owner lookup failed"));
                if message.sender != expected_sender
                    || message.tag != IPC_TAG
                    || message.payload() != b"process-A"
                {
                    fail("D6 IPC sender identity, tag or payload validation failed");
                }
                if message.transfer_count() != 1 {
                    fail("K3 IPC capability transfer count mismatch");
                }
                let received_handle = IpcHandle::from_raw(message.transfers()[0].handle);
                let rights = env.with_ipc(|ipc, ipc_env| {
                    let rights = ipc.rights_of(receiver, received_handle);
                    if let Ok(granted) = rights {
                        if granted != Rights::RECV {
                            fail("K3 IPC receive-only transfer granted unexpected rights");
                        }
                        match ipc.send_message(
                            ipc_env,
                            receiver,
                            received_handle,
                            0xDEAD,
                            b"unauthorized",
                        ) {
                            Err(IpcError::RightsDenied) => {}
                            _ => fail("K3 IPC receive-only capability authorized a send"),
                        }
                        if ipc.check_invariants().is_err() {
                            fail("K3 IPC invariants changed after denied send");
                        }
                        if ipc
                            .close_handle(ipc_env, receiver, received_handle)
                            .is_err()
                        {
                            fail("K3 IPC receiver could not close transferred capability");
                        }
                    }
                    rights
                });
                let transfer_rights = match rights {
                    Ok(rights) => rights,
                    Err(_) => fail("K3 IPC transferred capability was not installed for B"),
                };
                if transfer_rights.contains(Rights::SEND) || !transfer_rights.contains(Rights::RECV)
                {
                    fail("K3 IPC transferred capability rights were not restricted to receive");
                }
                // A cancelled receive is not a completed receive; advance B's protocol stage
                // only after the message and its transferred rights have been validated.
                require_stage(&STAGE_B, 0, 1, "process B IPC receive out of order");
                crate::serial("EUK: K3 denied IPC send with receive-only capability\\n");
                crate::serial("EUK: K3 live IPC request received; transferred rights verified\\n");
                let space_ptr =
                    crate::smp::cpu_local::current().active_space() as *mut AddressSpace;
                if space_ptr.is_null() {
                    fail("process B address space missing during IPC resume");
                }
                let mut physical = DirectPhys;
                // SAFETY: the switch hook has activated B's address space and CpuLocal names it.
                if unsafe { &*space_ptr }
                    .copy_to_user(&mut physical, frame.rdi, message.payload())
                    .is_err()
                {
                    fail("D6 IPC payload copy_to_user failed");
                }
                frame.rax = message.payload().len() as u64;
                frame.rdx = message.tag;
                crate::serial("EUK: K3 D6 IPC send/block/wake/resume accepted\n");
                crate::serial("EUK: K3 process B resumed through its saved kernel context\n");
            }
            n if n == Sysno::GetPid as u64 => {
                require_stage(&STAGE_B, 1, 2, "process B getpid out of order");
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process B getpid has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_B.load(Ordering::Acquire))
                {
                    fail("D5 scheduler identity does not match process B");
                }
                frame.rax = PID_B.load(Ordering::Acquire);
            }
            n if n == UNKNOWN_SYSCALL => {
                require_stage(&STAGE_B, 2, 3, "process B unknown syscall out of order");
                frame.rax = SyscallError::NoSys as i64 as u64;
            }
            n if n == Sysno::Write as u64 => {
                let stage = STAGE_B.load(Ordering::Acquire);
                if stage == 3 {
                    require_stage(&STAGE_B, 3, 4, "process B write out of order");
                    let result = user_write(frame, b"process-B", true);
                    if result != b"process-B".len() as i64 {
                        fail("process B user write length mismatch");
                    }
                    frame.rax = result as u64;
                } else if stage == 4 {
                    require_stage(&STAGE_B, 4, 5, "process B invalid write out of order");
                    let result = user_write(frame, b"process-B", true);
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
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("process B exit has no current thread"));
                let handle_b = processes
                    .owner_of_on(cpu, current)
                    .unwrap_or_else(|| fail("D5 process B owner missing"));
                let handle_a = processes
                    .root()
                    .unwrap_or_else(|| fail("D5 root process A missing"));
                let cleanup = env.with_ipc(|ipc, ipc_env| {
                    (
                        ipc.destroy_process(ipc_env, Pid(PID_A.load(Ordering::Acquire))),
                        ipc.destroy_process(ipc_env, Pid(PID_B.load(Ordering::Acquire))),
                        ipc.check_invariants(),
                    )
                });
                let (live_sync, waiting_sync) = env.sync_counts();
                if cleanup.0.is_err()
                    || cleanup.1.is_err()
                    || cleanup.2.is_err()
                    || live_sync != 0
                    || waiting_sync != 0
                {
                    fail("D6 IPC process endpoint teardown/invariants failed");
                }
                if processes.exit(env, handle_a, ExitStatus::Code(0)).is_err()
                    || processes.exit(env, handle_b, ExitStatus::Code(0)).is_err()
                {
                    fail("D5 process exit-group transition failed");
                }
                unsafe {
                    let cpu = crate::smp::cpu_local::current_id() as usize;
                    if cpu >= crate::smp::MAX_CPUS {
                        fail("K3 process B exit CPU is out of range");
                    }
                    (*K3_EXIT_PENDING.0.get())[cpu] = Some((current, handle_b, 0));
                }
                // Process A's blocked thread is terminated/reaped by ProcessTable::exit; B's
                // current stack is reclaimed only after the dispatcher switches to idle.
                release_runtime_state(processes, env);
                drop(state_guard);
                unsafe { dispatch::exit_current(k3_local_slot(), 0) }
            }
            _ => fail("unexpected syscall from process B"),
        },
        3 => match frame.rax {
            n if n == Sysno::GetPid as u64 => {
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("K3 AP process has no current thread"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_C.load(Ordering::Acquire))
                {
                    fail("K3 AP process D5 owner identity mismatch");
                }
                frame.rax = PID_C.load(Ordering::Acquire);
            }
            n if n == Sysno::Write as u64 => {
                let result = user_write(frame, MSG_C, false);
                if result != MSG_C.len() as i64 {
                    fail("K3 AP process user write failed");
                }
                frame.rax = result as u64;
            }
            n if n == Sysno::Exit as u64 => {
                if frame.rdi != 0 {
                    fail("K3 AP process returned a nonzero exit status");
                }
                let (processes, env) = unsafe { runtime_state(&state_guard) };
                let current = env
                    .scheduler
                    .current()
                    .unwrap_or_else(|| fail("K3 AP process exit has no current thread"));
                let handle = processes
                    .owner_of_on(cpu, current)
                    .unwrap_or_else(|| fail("K3 AP process owner missing at exit"));
                if processes
                    .live_owner_identity_on(cpu, current)
                    .map(|identity| identity.0)
                    != Some(PID_C.load(Ordering::Acquire))
                {
                    fail("K3 AP process exit identity mismatch");
                }
                if processes.exit(env, handle, ExitStatus::Code(0)).is_err() {
                    fail("K3 AP process exit transition failed");
                }
                let index = cpu as usize;
                if index >= crate::smp::MAX_CPUS {
                    fail("K3 AP process exit CPU is out of range");
                }
                unsafe {
                    (*K3_EXIT_PENDING.0.get())[index] = Some((current, handle, 0));
                }
                release_runtime_state(processes, env);
                drop(state_guard);
                unsafe { dispatch::exit_current(k3_local_slot(), 0) }
            }
            _ => {
                // The AP smoke process deliberately has no D6 endpoint; cross-CPU IPC wait
                // queues remain fail-closed until their waiter identities are CPU-qualified.
                frame.rax = SyscallError::NoSys as i64 as u64;
            }
        },
        _ => fail("K3 syscall from unknown active process"),
    }
}

/// Handles a classified ring-3 fault by terminating process B and restoring process A's
/// saved continuation. A's next syscall collects B's terminated thread and address space,
/// then reaps B's Zombie process slot through the parent wait path.
pub fn handle_user_fault(frame: &mut TrapFrame, cr2: u64) -> bool {
    let active = crate::smp::cpu_local::current().active_process();
    if (active != 2 && active != 3) || !frame.came_from_user() {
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
    let cpu = crate::smp::cpu_local::current_id();
    let state_guard = K3_RUNTIME_LOCK.lock();
    let (processes, env) = unsafe { runtime_state(&state_guard) };
    let current = env
        .scheduler
        .current()
        .unwrap_or_else(|| fail("user-fault containment has no current thread"));
    if active == 3 {
        let handle_c = processes
            .owner_of_on(cpu, current)
            .unwrap_or_else(|| fail("K3 AP fault containment cannot identify process C"));
        if processes
            .live_owner_identity_on(cpu, current)
            .map(|identity| identity.0)
            != Some(PID_C.load(Ordering::Acquire))
        {
            fail("K3 AP fault containment process identity mismatch");
        }
        if processes.exit(env, handle_c, ExitStatus::Code(-1)).is_err() {
            fail("K3 AP fault containment process exit transition failed");
        }
        let index = cpu as usize;
        if index >= crate::smp::MAX_CPUS {
            fail("K3 AP fault containment CPU is out of range");
        }
        unsafe {
            (*K3_EXIT_PENDING.0.get())[index] = Some((current, handle_c, -1));
        }
        release_runtime_state(processes, env);
        drop(state_guard);
        unsafe { dispatch::exit_current(k3_local_slot(), -1) }
    }
    let handle_b = processes
        .owner_of_on(cpu, current)
        .unwrap_or_else(|| fail("user-fault containment cannot identify process B"));
    let handle_a = processes
        .root()
        .unwrap_or_else(|| fail("user-fault containment lost surviving process A"));
    if processes.owner_of_on(0, env.thread_a) != Some(handle_a)
        || processes
            .live_owner_identity_on(0, env.thread_a)
            .map(|identity| identity.0)
            != Some(PID_A.load(Ordering::Acquire))
        || processes
            .live_owner_identity_on(cpu, current)
            .map(|identity| identity.0)
            != Some(PID_B.load(Ordering::Acquire))
        || processes.live()
            != if PID_C.load(Ordering::Acquire) != 0 {
                3
            } else {
                2
            }
    {
        fail("user-fault containment process/thread ownership invariant failed");
    }
    let pa = DATA_PA_A.load(Ordering::Acquire);
    let pb = DATA_PA_B.load(Ordering::Acquire);
    let physical = DirectPhys;
    if pa == pb
        || read_word(&physical, pa) != PROCESS_A_ARG
        || read_word(&physical, pb) != PROCESS_B_ARG
    {
        fail("user-fault containment lost process-private data isolation");
    }
    let pid_b = Pid(PID_B.load(Ordering::Acquire));
    let mut no_restart = NoRestart;
    let cleanup = env.with_ipc(|ipc, ipc_env| {
        (
            ipc.service_process_exited(ipc_env, pid_b, true, &mut no_restart),
            ipc.check_invariants(),
        )
    });
    if cleanup.0.is_err() || cleanup.1.is_err() {
        fail("K-SERVICE crash notification or D6 capability/IPC cleanup failed");
    }
    crate::serial("EUK: K-SERVICE EchoService crash detected; D6 process resources revoked\n");
    if processes.exit(env, handle_b, ExitStatus::Code(-1)).is_err()
        || env.scheduler.wake(env.thread_a).is_err()
    {
        fail("D5 faulted process termination or surviving-thread wake failed");
    }
    env.faulted_handle_b = Some(handle_b);
    unsafe {
        let cpu = crate::smp::cpu_local::current_id() as usize;
        if cpu >= crate::smp::MAX_CPUS {
            fail("K3 process fault CPU is out of range");
        }
        (*K3_EXIT_PENDING.0.get())[cpu] = Some((current, handle_b, -1));
    }
    crate::serial("EUK: K3 process B private data verified; process A data preserved\n");
    crate::serial(
        "EUK: K3 process B marked exiting; its stack and address space await switch completion\n",
    );
    crate::serial(
        "EUK: K3 user fault contained; dispatcher will resume process A on its own kernel stack\n",
    );
    crate::hh::dec(address);
    crate::serial("\n");
    // Release process-state borrows before switching to A; the incoming-stack callback performs
    // D5 thread/address-space reclamation after this stack is no longer executing.
    release_runtime_state(processes, env);
    drop(state_guard);
    // SAFETY: trap entry from ring 3 has IF clear and the dispatcher switches away from B.
    unsafe { dispatch::exit_current(k3_local_slot(), -1) }
}

fn syscall_failure(_error: UserError) -> ! {
    fail("invalid syscall return frame")
}

/// # Safety
/// Called only after U2 has activated a kernel root with a valid upper-half template and U4 has
/// loaded a verified GDT/TSS/IDT. Both D5 address spaces retain that kernel mapping; the H2
/// owner and frame adapter remain live for the complete non-returning test.
pub fn run<const N: usize>(frames: &mut KernelFrames<'_, '_, 64, 64, N>, kernel_root: u64) -> ! {
    ensure_bsp_cpu_local();
    k3_require_bsp();
    if kernel_root == 0 {
        fail("K3 runtime received a null kernel CR3");
    }
    crate::smp::cpu_local::current().set_active_cr3(kernel_root);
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
            .map_anon(&mut physical, frames, USER_IPC_VA, 4096, Perms::rw())
            .is_err()
        || space_a
            .load_bytes(&mut physical, USER_MSG_VA, MSG_A)
            .is_err()
    {
        fail("process A private user mappings");
    }

    #[cfg(not(euk_k_service))]
    let mut space_b = match AddressSpace::new(&mut physical, frames, kernel_root) {
        Ok(space) => space,
        Err(_) => fail("D5 process B address-space creation"),
    };
    #[cfg(not(euk_k_service))]
    let image_b = match loader::load(USER_ELF, &mut space_b, &mut physical, frames) {
        Ok(image) => image,
        Err(_) => fail("G4 process B ELF load"),
    };
    #[cfg(not(euk_k_service))]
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

    // D5 remains the sole process identity/ownership authority. The D3 Cluster owns one
    // dispatcher and disjoint kernel-stack arena per CPU; D5 records each local Handle with
    // its owning CPU so identical handles on different schedulers remain distinct.
    if !dispatch::install_hooks(&K3_CPU_HOOKS) {
        fail("K3 dispatcher hooks were already installed");
    }
    switch::install_hooks(k3_first_run, k3_thread_exit);
    unsafe extern "C" {
        static __text_start: u8;
        static __text_end: u8;
    }
    let pool_base = core::ptr::addr_of_mut!(K3_STACK_POOL) as usize;
    // K3_STACK_POOL is a high-half kernel-image object, not an identity-mapped physical
    // address. Each CPU receives a disjoint, page-aligned arena for its own KernelSlot.
    let pool_end = match pool_base.checked_add(K3_STACK_POOL_BYTES) {
        Some(end) => end,
        None => fail("K3 per-CPU kernel stack pool address overflow"),
    };
    let config = KThreadConfig {
        text_start: core::ptr::addr_of!(__text_start) as usize as u64,
        text_end: core::ptr::addr_of!(__text_end) as usize as u64,
        trampoline: switch::trampoline_address(),
    };
    for cpu in 0..crate::smp::MAX_CPUS {
        let offset = match cpu.checked_mul(K3_STACK_POOL_BYTES_PER_CPU) {
            Some(offset) => offset,
            None => fail("K3 per-CPU stack-pool offset overflow"),
        };
        let pool_lo = match pool_base.checked_add(offset) {
            Some(base) => base,
            None => fail("K3 per-CPU stack-pool base overflow"),
        };
        let pool_hi = match pool_lo.checked_add(K3_STACK_POOL_BYTES_PER_CPU) {
            Some(end) if end <= pool_end => end,
            _ => fail("K3 per-CPU stack-pool extent is invalid"),
        };
        let pool = match StackPool::new(
            pool_lo as u64,
            K3_STACK_POOL_BYTES_PER_CPU as u64,
            K3_STACK_BYTES,
            pool_hi as u64,
        ) {
            Ok(pool) => pool,
            Err(_) => fail("K3 per-CPU kernel stack pool"),
        };
        let cpu_config = KThreadConfig {
            text_start: config.text_start,
            text_end: config.text_end,
            trampoline: config.trampoline,
        };
        let kernel = match Kernel::new(
            cpu_config,
            pool,
            K3StackMem {
                lo: pool_lo,
                hi: pool_hi,
            },
        ) {
            Ok(kernel) => kernel,
            Err(_) => fail("K3 per-CPU dispatcher kernel/stack owner initialization"),
        };
        if K3_CLUSTER.install(cpu, kernel).is_err() {
            fail("K3 per-CPU dispatcher installation");
        }
        if cpu != 0 {
            let slot = K3_CLUSTER
                .slot(cpu)
                .unwrap_or_else(|| fail("K3 AP dispatcher slot is unavailable"));
            if slot
                .with(|kernel| kernel.create_idle(k3_entry(k3_ap_idle_entry), cpu as u64))
                .is_err()
            {
                fail("K3 AP dispatcher idle-thread creation");
            }
        }
    }
    let scheduler = &K3_SCHEDULER;
    if scheduler.create_idle(k3_entry(k3_idle), 0).is_err() {
        fail("K3 BSP dispatcher idle-thread creation");
    }
    // SAFETY: D6 IPC/SyncDomain wait-queue state remains BSP-owned. AP process C uses only
    // D5 GetPid/Write/Exit and never enters these cells; K3_RUNTIME_LOCK serializes D5 state.
    let sync = unsafe { &mut *K3_SYNC_STORAGE.0.get() };
    let ipc = unsafe { &mut *K3_IPC_STORAGE.0.get() };
    if ipc.check_invariants().is_err() || sync.live_objects() != 0 || sync.waiting_threads() != 0 {
        fail("K3 static D6 IPC/SyncDomain storage is not clean at startup");
    }
    // Start B first so its user-origin receive blocks before A sends the message.
    // With K-Service enabled, B is created by the transactional D5 ELF launcher; the K3-only
    // build retains the original static fixture path.
    let priority = Priority::new(4).unwrap();
    let mut processes = core::pin::pin!(ProcessTable::<4>::new());
    let handle_a = match processes.create(None, Limits::DEFAULT, space_a) {
        Ok(handle) => handle,
        Err(_) => fail("D5 process A registration"),
    };

    #[cfg(euk_k_service)]
    let mut service_table = ServiceTable::<4>::new();
    #[cfg(euk_k_service)]
    K3_SERVICE_TABLE_PTR.store(&mut service_table, Ordering::Release);
    #[cfg(euk_k_service)]
    let service_launch_guard = K3_RUNTIME_LOCK.lock();
    #[cfg(euk_k_service)]
    let (handle_b, thread_b) = {
        let mut launch_env = K3ServiceLaunchEnv {
            physical: &mut physical,
            frames,
            scheduler,
        };
        let mut factory = K3ServiceThreadFactory { scheduler };
        let catalog = ServiceImageCatalog::<1>::new([Some(ServiceImage::new(
            b"echo",
            USER_ELF,
            PROCESS_B_ARG,
            crate::k_service::RestartPolicy::Never,
        ))])
        .unwrap_or_else(|_| fail("K-SERVICE image catalog validation failed"));
        let spawned = match launch_catalog_service(
            &catalog,
            &mut service_table,
            processes.as_mut().get_mut(),
            &mut launch_env,
            &mut factory,
            b"echo",
            Some(handle_a),
            Limits::DEFAULT,
            kernel_root,
        ) {
            Ok(spawned) => spawned,
            Err(_) => fail("K-SERVICE transactional D5 ELF launch failed"),
        };
        // The new thread is Ready but cannot run until the runtime lock is released. Finish
        // its private mappings now; its D5-derived CR3/PID binding is published below.
        let (memory, frame_alloc) = launch_env.phys();
        let space = match processes.space_mut(spawned.process) {
            Ok(Some(space)) => space,
            _ => fail("K-SERVICE D5-owned address space missing after launch"),
        };
        if space
            .map_anon(memory, frame_alloc, USER_DATA_VA, 4096, Perms::rw())
            .is_err()
            || space
                .map_anon(memory, frame_alloc, USER_MSG_VA, 4096, Perms::ro())
                .is_err()
            || space
                .map_anon(memory, frame_alloc, USER_IPC_VA, 4096, Perms::rw())
                .is_err()
            || space.load_bytes(memory, USER_MSG_VA, MSG_B).is_err()
        {
            fail("K-SERVICE private user mappings");
        }
        drop(launch_env);
        (spawned.process, spawned.thread)
    };

    #[cfg(not(euk_k_service))]
    let handle_b = match processes.create(Some(handle_a), Limits::DEFAULT, space_b) {
        Ok(handle) => handle,
        Err(_) => fail("D5 process B registration"),
    };
    #[cfg(not(euk_k_service))]
    let thread_b = match scheduler.create_in_space(
        k3_entry(k3_process_entry),
        PROCESS_B_ARG,
        priority,
        K3_ADDRESS_SPACE_B,
    ) {
        Ok(thread) => thread,
        Err(_) => fail("D5 process B thread/stack allocation"),
    };

    let thread_a = match scheduler.create_in_space(
        k3_entry(k3_process_entry),
        PROCESS_A_ARG,
        priority,
        K3_ADDRESS_SPACE_A,
    ) {
        Ok(thread) => thread,
        Err(_) => fail("D5 process A thread/stack allocation"),
    };
    let canonical_spaces = k3_local_slot().with(|kernel| {
        (
            kernel.address_space_of(thread_a).ok(),
            kernel.address_space_of(thread_b).ok(),
        )
    });
    if canonical_spaces != (Some(K3_ADDRESS_SPACE_A), Some(K3_ADDRESS_SPACE_B)) {
        fail("K3 canonical scheduler address-space ownership mismatch");
    }
    #[cfg(euk_k_service)]
    if processes
        .add_thread_on(handle_a, 0, thread_a, None, TlsContext::default())
        .is_err()
        || processes
            .prepare_launch_on(handle_a, 0, thread_a, &image_a.loaded, PROCESS_A_ARG)
            .is_err()
    {
        fail("D5 client process thread ownership or launch preparation");
    }
    #[cfg(not(euk_k_service))]
    if processes
        .add_thread_on(handle_a, 0, thread_a, None, TlsContext::default())
        .is_err()
        || processes
            .add_thread_on(handle_b, 0, thread_b, None, TlsContext::default())
            .is_err()
        || processes
            .prepare_launch_on(handle_a, 0, thread_a, &image_a.loaded, PROCESS_A_ARG)
            .is_err()
        || processes
            .prepare_launch_on(handle_b, 0, thread_b, &image_b.loaded, PROCESS_B_ARG)
            .is_err()
    {
        fail("D5 process thread ownership or launch preparation");
    }
    if processes.live() != 2
        || processes.state(handle_a) != Ok(ProcState::Running)
        || processes.state(handle_b) != Ok(ProcState::Running)
        || processes.owner_of_on(0, thread_a) != Some(handle_a)
        || processes.owner_of_on(0, thread_b) != Some(handle_b)
    {
        fail("D5 ProcessTable ownership invariant");
    }

    let launch_a = match processes.launch_info_on(0, thread_a) {
        Some(launch) => launch,
        None => fail("D5 process A launch record"),
    };
    let launch_b = match processes.launch_info_on(0, thread_b) {
        Some(launch) => launch,
        None => fail("D5 process B launch record"),
    };
    if launch_a.pid == launch_b.pid || launch_a.cr3 == launch_b.cr3 {
        fail("D5 ProcessTable returned aliased process identity or CR3");
    }

    let space_a_ptr = match processes.space_mut(handle_a) {
        Ok(Some(space)) => space as *mut AddressSpace,
        _ => fail("K3 process A address-space pointer publication"),
    };
    let space_b_ptr = match processes.space_mut(handle_b) {
        Ok(Some(space)) => space as *mut AddressSpace,
        _ => fail("K3 process B address-space pointer publication"),
    };
    if space_a_ptr == space_b_ptr {
        fail("K3 process address-space pointer map aliases");
    }
    let address_space_a = AddressSpaceRegistry::<4>::id_for_process_slot(handle_a.index())
        .unwrap_or_else(|_| fail("K3 process A has no scheduler address-space slot"));
    let address_space_b = AddressSpaceRegistry::<4>::id_for_process_slot(handle_b.index())
        .unwrap_or_else(|_| fail("K3 process B has no scheduler address-space slot"));
    if address_space_a != K3_ADDRESS_SPACE_A || address_space_b != K3_ADDRESS_SPACE_B {
        fail("K3 initial process slots do not match their scheduler address-space identities");
    }
    K3_CR3_A.store(launch_a.cr3, Ordering::Release);
    K3_CR3_B.store(launch_b.cr3, Ordering::Release);
    K3_SPACE_A.store(space_a_ptr, Ordering::Release);
    K3_SPACE_B.store(space_b_ptr, Ordering::Release);
    if K3_ADDRESS_SPACES
        .register(AddressSpaceBinding {
            id: address_space_a,
            cr3: launch_a.cr3,
            pid: launch_a.pid.0,
            space: space_a_ptr as usize,
        })
        .is_err()
        || K3_ADDRESS_SPACES
            .register(AddressSpaceBinding {
                id: address_space_b,
                cr3: launch_b.cr3,
                pid: launch_b.pid.0,
                space: space_b_ptr as usize,
            })
            .is_err()
    {
        fail("K3 D5 address-space binding registry publication");
    }
    if K3_CR3_A.load(Ordering::Acquire) != launch_a.cr3
        || K3_CR3_B.load(Ordering::Acquire) != launch_b.cr3
        || K3_SPACE_A.load(Ordering::Acquire) != space_a_ptr
        || K3_SPACE_B.load(Ordering::Acquire) != space_b_ptr
    {
        fail("K3 thread-to-address-space map publication verification");
    }
    crate::serial("EUK: K3 canonical address-space identities registered\n");
    #[cfg(euk_k_service)]
    drop(service_launch_guard);

    let pid_a = Pid(launch_a.pid.0);
    let pid_b = Pid(launch_b.pid.0);
    if ipc.register_process(pid_a).is_err() || ipc.register_process(pid_b).is_err() {
        fail("K3 D6 IPC process registration");
    }
    let (ipc_handle_a, ipc_handle_b, transfer_handle_a, _transfer_handle_b) =
        scheduler.with(|sched| {
            let mut ipc_env = IpcEnv {
                sched,
                sync: &mut *sync,
            };
            if ipc.initialize_service_directory().is_err() {
                fail("K-SERVICE D6 directory initialization");
            }
            let directory_b = match ipc.grant_service_directory(pid_b, Rights::REGISTER) {
                Ok(handle) => handle,
                Err(_) => fail("K-SERVICE REGISTER directory capability assignment"),
            };
            let directory_a = match ipc.grant_service_directory(pid_a, Rights::LOOKUP) {
                Ok(handle) => handle,
                Err(_) => fail("K-SERVICE LOOKUP directory capability assignment"),
            };
            let listener = match ipc.create_service_listener(&mut ipc_env, pid_b) {
                Ok(handle) => handle,
                Err(_) => fail("K-SERVICE EchoService listener creation"),
            };
            if ipc
                .register_listener_service(
                    pid_b,
                    directory_b,
                    b"echo",
                    listener,
                    RestartPolicy::Never,
                    Access::Open,
                    ServiceLimits::DEFAULT,
                )
                .is_err()
            {
                fail("K-SERVICE EchoService registration in D6 directory");
            }
            if !matches!(
                ipc.lookup_service(pid_b, directory_b, b"echo"),
                Err(crate::d6::object::Error::RightsDenied)
            ) {
                fail(
                    "K-SERVICE service owner with REGISTER-only directory gained LOOKUP authority",
                );
            }
            let unauthorized_listener = match ipc.create_service_listener(&mut ipc_env, pid_a) {
                Ok(handle) => handle,
                Err(_) => fail("K-SERVICE negative registration listener creation"),
            };
            let denied_register = ipc.register_listener_service(
                pid_a,
                directory_a,
                b"denied",
                unauthorized_listener,
                RestartPolicy::Never,
                Access::Open,
                ServiceLimits::DEFAULT,
            );
            if !matches!(denied_register, Err(crate::d6::object::Error::RightsDenied)) {
                fail("K-SERVICE LOOKUP-only client unexpectedly registered a service");
            }
            crate::serial("EUK: K-SERVICE directory REGISTER/LOOKUP rights enforced\n");
            if ipc
                .close_handle(&mut ipc_env, pid_a, unauthorized_listener)
                .is_err()
            {
                fail("K-SERVICE negative registration listener cleanup");
            }
            let client = match ipc.connect_service(&mut ipc_env, pid_a, directory_a, b"echo") {
                Ok(handle) => handle,
                Err(_) => fail("K-SERVICE client lookup/connect through D6 directory"),
            };
            let (server, peer) = match ipc.accept_service(&mut ipc_env, pid_b, listener) {
                Ok(connection) => connection,
                Err(_) => fail("K-SERVICE EchoService accept"),
            };
            if peer
                != K3IpcRuntime::owner_for(pid_a).unwrap_or_else(|_| fail("K-SERVICE client owner"))
            {
                fail("K-SERVICE accepted peer identity mismatch");
            }
            let transfer = match ipc.create_pair(&mut ipc_env, pid_a, pid_b) {
                Ok(pair) => pair,
                Err(_) => fail("K3 D6 capability-transfer endpoint-pair creation"),
            };
            (client, server, transfer.0, transfer.1)
        });
    crate::serial("EUK: K-SERVICE EchoService registered; D6 directory CONNECT/ACCEPT completed\n");
    let recv_only_probe_handle_a = match ipc.duplicate_handle(pid_a, ipc_handle_a, Rights::RECV) {
        Ok(handle) => handle,
        Err(_) => fail("K3 RECV-only capability creation for negative authorization test"),
    };
    if ipc.check_invariants().is_err() {
        fail("K3 D6 IPC invariants after endpoint-pair creation");
    }

    crate::serial("EUK: K3 dispatcher owns distinct per-process kernel stacks\n");

    let (data_a, data_b, mapped_pages) = {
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
        let restricted_handle_bytes = (recv_only_probe_handle_a.raw() as u64).to_le_bytes();
        if space_a_ref
            .copy_to_user(&mut physical, USER_DATA_VA + 8, &restricted_handle_bytes)
            .is_err()
        {
            fail("K3 RECV-only capability handle could not be published to process A");
        }
        let (data_b, _) = match space_b_ref.translate(&physical, USER_DATA_VA) {
            Ok(Some(mapping)) => mapping,
            _ => fail("process B private data translation"),
        };
        if data_a == data_b {
            fail("D5 process data pages alias");
        }
        (
            data_a,
            data_b,
            space_a_ref.mapped_pages() + space_b_ref.mapped_pages(),
        )
    };
    PID_A.store(launch_a.pid.0, Ordering::Release);
    PID_B.store(launch_b.pid.0, Ordering::Release);
    K3_LIVE_PROCESSES.store(2, Ordering::Release);
    DATA_PA_A.store(data_a & !0xFFF, Ordering::Release);
    DATA_PA_B.store(data_b & !0xFFF, Ordering::Release);
    KERNEL_CR3.store(kernel_root, Ordering::Release);

    let bsp = crate::stacks::bsp_layout();
    let (_, kernel_stack_base, kernel_stack_len) = bsp.stacks[0];
    let kernel_stack_top = match kernel_stack_base.checked_add(kernel_stack_len) {
        Some(top) => top,
        None => fail("syscall kernel stack overflow"),
    };
    if crate::smp::cpu_local::set_current_kernel_stack(kernel_stack_top).is_err() {
        fail("per-CPU syscall kernel stack validation");
    }

    // --k3-runtime composes the existing C3 IRQ self-test/controller before high-half
    // activation. It leaves the shared PIC initialized and all lines masked; K3 only unmasks
    // IRQ0 after its timer handler and D6 state are ready.
    if !crate::CONTROLLER_READY.load(Ordering::Acquire) {
        fail("K3 runtime requires the initialized C3 PIC/IRQ controller");
    }
    crate::serial("EUK: K3 legacy PIC controller ready; IRQ lines remain masked\n");

    let mut msr = unsafe { HwUserMsr::new() };
    let percpu = crate::smp::cpu_local::current() as *const _ as u64;
    if program_syscall(&mut msr, syscall_entry_address(), percpu).is_err() {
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
    crate::serial(
        "EUK: K-SERVICE D6 directory and connected endpoints registered for both processes\n",
    );
    crate::serial("EUK: K3 activating process B CR3\n");

    let mut process_env = core::pin::pin!(K3ProcessEnv {
        physical: &mut physical,
        frames,
        scheduler,
        sync: K3_SYNC_STORAGE.0.get(),
        ipc: K3_IPC_STORAGE.0.get(),
        ipc_handle_a,
        ipc_handle_b,
        transfer_handle_a,
        thread_a,
        cpu_a: 0,
        thread_b,
        cpu_b: 0,
        thread_c: None,
        cpu_c: None,
        handle_c: None,
        faulted_handle_b: None,
    });
    let process_table_ptr = processes.as_mut().get_mut() as *mut ProcessTable<4>;
    PROCESS_TABLE_PTR.store(process_table_ptr, Ordering::Release);
    let process_env_ptr = process_env.as_mut().get_mut() as *mut K3ProcessEnv<'_>;
    // SAFETY: run() is non-returning; the pinned stack object and all borrowed owners outlive
    // every syscall and teardown operation. The pointer is used only by BSP-pinned process threads.
    let process_env_ptr: *mut K3ProcessEnv<'static> =
        unsafe { core::mem::transmute(process_env_ptr) };
    PROCESS_ENV_PTR.store(process_env_ptr, Ordering::Release);
    K3_CLUSTER_READY.store(true, Ordering::Release);
    drop(processes);
    drop(process_env);

    let expected_ap_schedulers =
        (crate::smp::cpu_local::online_mask() & !1u64).count_ones() as usize;
    let mut ap_startup_spins = 0usize;
    while K3_AP_SCHEDULERS_ONLINE.load(Ordering::Acquire) < expected_ap_schedulers {
        if ap_startup_spins >= 50_000_000 {
            fail("K3 AP dispatcher startup timed out");
        }
        ap_startup_spins += 1;
        core::hint::spin_loop();
    }
    if expected_ap_schedulers != 0 {
        crate::serial("EUK: K3 AP schedulers online\n");
        let online = crate::smp::cpu_local::online_mask();
        let ap_cpu = (1..crate::smp::MAX_CPUS)
            .find(|cpu| online & (1u64 << cpu) != 0)
            .unwrap_or_else(|| fail("K3 AP scheduler count has no online AP target"));

        let state_guard = K3_RUNTIME_LOCK.lock();
        let (processes, env) = unsafe { runtime_state(&state_guard) };
        let (space_c, image_c) = {
            let (physical, frames) = env.phys();
            let mut space = match AddressSpace::new(physical, frames, kernel_root) {
                Ok(space) => space,
                Err(_) => fail("D5 AP process C address-space creation"),
            };
            let image = match loader::load(USER_ELF, &mut space, physical, frames) {
                Ok(image) => image,
                Err(_) => fail("G4 AP process C ELF load"),
            };
            if space
                .map_anon(physical, frames, USER_DATA_VA, 4096, Perms::rw())
                .is_err()
                || space
                    .map_anon(physical, frames, USER_MSG_VA, 4096, Perms::ro())
                    .is_err()
                || space.load_bytes(physical, USER_MSG_VA, MSG_C).is_err()
            {
                fail("K3 AP process C private user mappings");
            }
            (space, image)
        };
        let handle_a = processes
            .root()
            .unwrap_or_else(|| fail("K3 AP process C has no parent process A"));
        let handle_c = match processes.create(Some(handle_a), Limits::DEFAULT, space_c) {
            Ok(handle) => handle,
            Err(_) => fail("D5 AP process C registration"),
        };
        let thread_c = match scheduler.create_in_space_on(
            ap_cpu,
            k3_entry(k3_process_entry),
            3,
            priority,
            K3_ADDRESS_SPACE_C,
        ) {
            Ok(thread) => thread,
            Err(_) => fail("D5 AP process C thread/stack allocation"),
        };
        if processes
            .add_thread_on(
                handle_c,
                ap_cpu as u32,
                thread_c,
                None,
                TlsContext::default(),
            )
            .is_err()
            || processes
                .prepare_launch_on(
                    handle_c,
                    ap_cpu as u32,
                    thread_c,
                    &image_c.loaded,
                    PROCESS_C_ARG,
                )
                .is_err()
        {
            fail("D5 AP process C thread ownership or launch preparation");
        }
        let launch_c = processes
            .launch_info_on(ap_cpu as u32, thread_c)
            .unwrap_or_else(|| fail("D5 AP process C launch record"));
        let canonical_space_c = K3_CLUSTER
            .slot(ap_cpu)
            .unwrap_or_else(|| fail("K3 AP process C dispatcher slot missing"))
            .with(|kernel| kernel.address_space_of(thread_c).ok());
        if canonical_space_c != Some(K3_ADDRESS_SPACE_C) {
            fail("K3 AP process C canonical address-space ownership mismatch");
        }
        let space_c_ptr = match processes.space_mut(handle_c) {
            Ok(Some(space)) => space as *mut AddressSpace,
            _ => fail("K3 AP process C address-space pointer publication"),
        };
        if space_c_ptr.is_null() || launch_c.cr3 == 0 {
            fail("K3 AP process C address-space publication is invalid");
        }
        let address_space_c = AddressSpaceRegistry::<4>::id_for_process_slot(handle_c.index())
            .unwrap_or_else(|_| fail("K3 AP process C has no scheduler address-space slot"));
        if address_space_c != K3_ADDRESS_SPACE_C
            || K3_ADDRESS_SPACES
                .register(AddressSpaceBinding {
                    id: address_space_c,
                    cr3: launch_c.cr3,
                    pid: launch_c.pid.0,
                    space: space_c_ptr as usize,
                })
                .is_err()
        {
            fail("K3 AP process C D5 address-space binding registry publication");
        }
        K3_CR3_C.store(launch_c.cr3, Ordering::Release);
        K3_SPACE_C.store(space_c_ptr, Ordering::Release);
        PID_C.store(launch_c.pid.0, Ordering::Release);
        env.thread_c = Some(thread_c);
        env.cpu_c = Some(ap_cpu as u32);
        env.handle_c = Some(handle_c);
        K3_LIVE_PROCESSES.store(3, Ordering::Release);
        release_runtime_state(processes, env);
        drop(state_guard);

        // The AP's exit path performs a remote TLB shootdown that must be acknowledged by BSP.
        // Keep BSP IPI delivery enabled while the independent AP process runs and is reclaimed.
        unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
        k3_kick_cpu(ap_cpu);
        let mut ap_process_spins = 0usize;
        while K3_LIVE_PROCESSES.load(Ordering::Acquire) > 2 {
            if ap_process_spins >= 50_000_000 {
                fail("K3 AP ring-3 process did not exit");
            }
            ap_process_spins += 1;
            core::hint::spin_loop();
        }
        if !K3_AP_USER_WRITE_SEEN.load(Ordering::Acquire) {
            fail("K3 AP ring-3 process did not complete its user Write syscall");
        }
        unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
        crate::serial("EUK: K3 AP ring-3 process and syscall path verified\n");
    }

    // Install the timer only after the D5/D6 state and its pinned environment are published.
    install_k3_timer();

    // The first real dispatcher switch selects B, activates its D5 CR3, and installs its
    // own TSS.RSP0/SYSCALL stack before the new-thread trampoline enters ring 3.
    // SAFETY: U4 is armed, both process roots share the verified kernel upper half, the K3
    // dispatcher hooks are installed, and all scheduler/process state is pinned and published.
    if unsafe { dispatch::reschedule(k3_local_slot()) }.is_err() {
        fail("K3 initial architecture context switch failed");
    }
    fail("K3 bootstrap context unexpectedly resumed after process execution");
}
