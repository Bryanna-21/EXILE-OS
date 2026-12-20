//! Opt-in Batch 8 boot path using Nebula's canonical EUK dispatcher.
//! This is deliberately separate from the legacy Batch 7 runtime until the
//! Batch 11 IPC/process lifecycle has been migrated.
use super::*;
use core::sync::atomic::AtomicU32;
use omni8::process_table::{ProcessId, ProcessState, ProcessTable};

// Keep the ring-3 process ABI identity aligned with the user probe contract.
const USER_PROCESS_ABI_ID: u32 = 3;
use crate::nebula_scheduler_core::{
    dispatch::{self, CpuHooks, KernelSlot},
    kstack::{GUARD_BYTES, StackPool},
    kthread::{Config, MemError, StackMemory, ThreadParams},
    omni::{LegacyThreadMap, SyscallRuntime},
    switch,
    thread::{Priority, State},
};
use omni_kernel7::{msr, sched::SpaceId, syscall::{NebulaSyscallBinding, PerCpu, SyscallFrame, install_nebula_syscall_binding, install_syscall_hook}};
use omni11::sys::{CanonicalIpcScheduler, IpcKernel, IpcUserMemory};
use omni11::status as ipc_status;

static IPC: IpcKernel<'static> = IpcKernel::new_canonical();
static PROCESS_TABLE: Global<ProcessTable> = Global::new(ProcessTable::new());
static BOOT_INFO_PTR: AtomicU64 = AtomicU64::new(0);
static BOOT_RAM_TOP: AtomicU64 = AtomicU64::new(0);

/// Resolve one validated Multiboot payload using the boot identity-map readers.
/// The returned physical range remains reserved by init_memory and mapped below CEILING.
fn boot_module_range(name: &[u8]) -> Option<(u64, usize)> {
    let info_ptr = BOOT_INFO_PTR.load(Ordering::Acquire);
    let ram_top = BOOT_RAM_TOP.load(Ordering::Acquire);
    if info_ptr < PAGE_SIZE
        || info_ptr % 4 != 0
        || info_ptr.checked_add(omni8::multiboot::INFO_BYTES as u64)? > CEILING
        || ram_top <= PAGE_SIZE
        || ram_top > CEILING
    {
        return None;
    }
    // SAFETY: omni8_main validated this exact handoff structure before entering the runtime;
    // init_memory reserves the information block and its module metadata from frame allocation.
    let info = unsafe {
        core::slice::from_raw_parts(info_ptr as *const u8, omni8::multiboot::INFO_BYTES)
    };
    let module = omni8::modules::find_named(
        info,
        ram_top,
        name,
        read_phys_u32,
        read_phys_u8,
    ).ok()?;
    let length = usize::try_from(module.len()).ok()?;
    if length == 0 { return None; }
    Some((module.start, length))
}


struct NebulaIpcMemory;

impl NebulaIpcMemory {
    fn validated_root(space: SpaceId, addr: u64, len: usize, write: bool) -> Option<u64> {
        let root = address_space_root(space)?;
        // Authorize only against the page tables currently loaded for this canonical thread.
        if read_cr3() != root { return None; }
        let end = addr.checked_add(len as u64)?;
        if end > omni_kernel7::uaccess::USER_TOP {
            return None;
        }
        let mut current = addr;
        while current < end {
            let mapping = translate(&Identity, root, current)?;
            if !mapping.user || (write && !mapping.write) || mapping.phys >= CEILING {
                return None;
            }
            let count = core::cmp::min(
                PAGE_SIZE - (current & (PAGE_SIZE - 1)),
                end - current,
            );
            if mapping.phys.checked_add(count).is_none_or(|physical_end| physical_end > CEILING) {
                return None;
            }
            current += count;
        }
        Some(root)
    }

    fn copy_in(space: SpaceId, addr: u64, bytes: &mut [u8]) -> Result<(), i64> {
        let root = Self::validated_root(space, addr, bytes.len(), false)
            .ok_or(ipc_status::FAULT)?;
        let mut copied = 0usize;
        while copied < bytes.len() {
            let virtual_address = addr.checked_add(copied as u64).ok_or(ipc_status::FAULT)?;
            let mapping = translate(&Identity, root, virtual_address).ok_or(ipc_status::FAULT)?;
            let count = core::cmp::min(
                (PAGE_SIZE - (virtual_address & (PAGE_SIZE - 1))) as usize,
                bytes.len() - copied,
            );
            // SAFETY: the full user range was prevalidated against the active canonical
            // page tables; physical frames are identity-mapped below CEILING.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    mapping.phys as *const u8,
                    bytes.as_mut_ptr().add(copied),
                    count,
                );
            }
            copied += count;
        }
        Ok(())
    }
}

impl IpcUserMemory for NebulaIpcMemory {
    fn copy_in(&self, space: SpaceId, addr: u64, out: &mut [u8]) -> Result<(), i64> {
        Self::copy_in(space, addr, out)
    }
    fn copy_out(&self, space: SpaceId, addr: u64, data: &[u8]) -> Result<(), i64> {
        // Validate the entire destination before the first physical write: a bad later page
        // must never leave a partially delivered IPC result in user memory.
        let root = Self::validated_root(space, addr, data.len(), true).ok_or(ipc_status::FAULT)?;
        let mut copied = 0usize;
        while copied < data.len() {
            let virtual_address = addr.checked_add(copied as u64).ok_or(ipc_status::FAULT)?;
            let mapping = translate(&Identity, root, virtual_address).ok_or(ipc_status::FAULT)?;
            let count = core::cmp::min(
                (PAGE_SIZE - (virtual_address & (PAGE_SIZE - 1))) as usize,
                data.len() - copied,
            );
            // SAFETY: the complete writable user range was validated above.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr().add(copied),
                    mapping.phys as *mut u8,
                    count,
                );
            }
            copied += count;
        }
        Ok(())
    }
    fn probe_write(&self, space: SpaceId, addr: u64, len: u64) -> Result<(), i64> {
        let length = usize::try_from(len).map_err(|_| ipc_status::FAULT)?;
        Self::validated_root(space, addr, length, true)
            .map(|_| ())
            .ok_or(ipc_status::FAULT)
    }
}

unsafe extern "C" fn nebula_ipc_syscall_dispatch(frame: *mut SyscallFrame) {
    if frame.is_null() { return; }
    // SAFETY: the SYSCALL stub owns this frame exclusively for this invocation.
    let frame = unsafe { &mut *frame };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    let caller = IDENTITIES.with_ref(|identities| runtime.current_legacy_id(identities));
    let Some(caller) = caller else {
        frame.rax = ipc_status::INVALID_STATE as u64;
        return;
    };
    let space = IDENTITIES.with_ref(|identities| {
        runtime.address_space_of_legacy(identities, caller).ok().flatten()
    });
    let Some(space) = space else {
        frame.rax = ipc_status::INVALID_STATE as u64;
        return;
    };
    // SAFETY: IDENTITIES is static and its mutable operations are serialized at
    // scheduler boundaries; the adapter never holds a reference across a switch.
    let scheduler = unsafe { CanonicalIpcScheduler::new(&runtime, IDENTITIES.as_mut_ptr()) };
    if !IPC.syscall_with_context(&scheduler, &NebulaIpcMemory, caller, space, frame) {
        frame.rax = ipc_status::NO_SYS as u64;
    }
    // SAFETY: the canonical dispatcher remains installed and the syscall return boundary
    // is the required preemption point after an IPC wake or cancellation.
    let _ = unsafe { runtime.preempt_point() };
}

const THREADS: usize = 8;
const STACK_BYTES: u64 = 16 * 1024;
const SLOT_BYTES: u64 = STACK_BYTES + GUARD_BYTES;
const ARENA_BYTES: usize = THREADS * SLOT_BYTES as usize;

#[repr(C, align(4096))]
struct StackArena([u8; ARENA_BYTES]);

static ARENA: Global<StackArena> = Global::new(StackArena([0; ARENA_BYTES]));
static SLOT: KernelSlot<THREADS, IdentityStackMemory> = KernelSlot::new();
struct IdentityMapCell(UnsafeCell<LegacyThreadMap<THREADS>>);
unsafe impl Sync for IdentityMapCell {}
impl IdentityMapCell {
    const fn new() -> Self { Self(UnsafeCell::new(LegacyThreadMap::new())) }
    fn as_mut_ptr(&'static self) -> *mut LegacyThreadMap<THREADS> {
        self.0.get()
    }
    fn with_ref<R>(&self, f: impl FnOnce(&LegacyThreadMap<THREADS>) -> R) -> R {
        // SAFETY: single-CPU execution prevents overlap with the exclusive setup/reap closure.
        unsafe { f(&*self.0.get()) }
    }
    fn with_mut<R>(&self, f: impl FnOnce(&mut LegacyThreadMap<THREADS>) -> R) -> R {
        // SAFETY: setup is single-CPU; this closure is the only mutable access path.
        unsafe { f(&mut *self.0.get()) }
    }
}
static IDENTITIES: IdentityMapCell = IdentityMapCell::new();
static PERCPU: Global<PerCpu> = Global::new(PerCpu { kernel_rsp: 0, user_rsp: 0 });
static RESCHED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static COMPLETED: AtomicU32 = AtomicU32::new(0);
static USER_ROOT: AtomicU64 = AtomicU64::new(0);
struct BindingCell(UnsafeCell<core::mem::MaybeUninit<NebulaSyscallBinding<THREADS, IdentityStackMemory>>>);
unsafe impl Sync for BindingCell {}
impl BindingCell {
    const fn new() -> Self { Self(UnsafeCell::new(core::mem::MaybeUninit::uninit())) }
    fn initialize(&'static self) -> &'static NebulaSyscallBinding<THREADS, IdentityStackMemory> {
        // SAFETY: called exactly once during single-CPU boot, after the identity map is populated.
        unsafe {
            let ptr = (*self.0.get()).as_mut_ptr();
            ptr.write(NebulaSyscallBinding::new(&SLOT, IDENTITIES.as_mut_ptr()));
            &*ptr
        }
    }
}
static BINDING: BindingCell = BindingCell::new();

struct IdentityStackMemory {
    base: u64,
    end: u64,
}
unsafe impl Send for IdentityStackMemory {}

impl IdentityStackMemory {
    fn new(base: u64, len: u64) -> Option<Self> {
        Some(Self { base, end: base.checked_add(len)? })
    }
    fn range(&self, addr: u64, len: usize) -> Option<*mut u8> {
        let end = addr.checked_add(len as u64)?;
        if addr < self.base || end > self.end { return None; }
        Some(addr as *mut u8)
    }
}
impl StackMemory for IdentityStackMemory {
    fn write(&mut self, addr: u64, data: &[u8]) -> Result<(), MemError> {
        let dst = self.range(addr, data.len()).ok_or(MemError)?;
        // SAFETY: the arena is static, identity-mapped kernel BSS; range() bounds-checks it.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len()) };
        Ok(())
    }
    fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
        let len = usize::try_from(len).map_err(|_| MemError)?;
        let dst = self.range(addr, len).ok_or(MemError)?;
        // SAFETY: the arena is static, identity-mapped kernel BSS; range() bounds-checks it.
        unsafe { core::ptr::write_bytes(dst, 0, len) };
        Ok(())
    }
}

static CPU_HOOKS: CpuHooks = CpuHooks {
    cpu_id: || 0,
    irq_save,
    irq_restore,
    preempt_disable: || {},
    preempt_enable: || {},
    fpu_init,
    fpu_switch,
    set_resched: || RESCHED.store(true, Ordering::Release),
    take_resched: || RESCHED.swap(false, Ordering::AcqRel),
    kick_cpu: |_| {},
    switch_thread,
    switch_complete: |_| {},
};

fn irq_save() -> bool {
    let flags: u64;
    // SAFETY: privileged interrupt masking in the boot CPU.
    unsafe { asm!("pushfq", "pop {}", "cli", out(reg) flags, options(nomem)) };
    flags & (1 << 9) != 0
}
fn irq_restore(enabled: bool) {
    // SAFETY: restore only the caller's IF state.
    unsafe {
        if enabled { asm!("sti", options(nomem, nostack)); }
        else { asm!("cli", options(nomem, nostack)); }
    }
}
unsafe fn fpu_init(area: *mut u8) {
    // SAFETY: dispatcher supplies a 64-byte-aligned FPU area of FPU_BYTES.
    unsafe { asm!("fninit", "fxsave64 [{}]", in(reg) area, options(nostack)) };
}
unsafe fn fpu_switch(prev: *mut u8, next: *const u8) {
    // SAFETY: both areas are dispatcher-owned, 64-byte-aligned and FPU_BYTES long.
    unsafe {
        asm!("fxsave64 [{}]", in(reg) prev, options(nostack));
        asm!("fxrstor64 [{}]", in(reg) next, options(nostack));
    }
}

fn switch_thread(_handle: crate::nebula_scheduler_core::thread::Handle, stack_top: u64, space: u16) {
    let root = address_space_root(space)
        .unwrap_or_else(|| fail("Nebula switch selected an unregistered address space"));
    if read_cr3() != root { write_cr3(root); }
    // SAFETY: switch hook runs on the BSP with IF=0 and the TSS/per-CPU objects are static.
    unsafe {
        let tss = TSS.get().as_mut().map(|t| t.0.set_rsp0(stack_top));
        if !matches!(tss, Some(Ok(()))) { fail("Nebula switch TSS.RSP0"); }
        PERCPU.get().kernel_rsp = stack_top;
    }
}

extern "sysv64" fn first_run() {
    let previous = SLOT.with(|kernel| kernel.complete_switch_prev())
        .unwrap_or_else(|_| fail("Nebula first-run switch completion"));
    (CPU_HOOKS.switch_complete)(previous);
    // A never-run thread inherits IF=0 from the switch boundary; enable interrupts
    // only after its first-run completion has released the outgoing scheduler state.
    irq_restore(true);
}
fn record_process_exit(abi_id: u32, status: i32) {
    // Worker threads are not processes. Only explicitly registered process ABI identities
    // participate in process-table lifecycle transitions.
    if unsafe { PROCESS_TABLE.get().by_abi_thread(abi_id) }.is_some() {
        unsafe {
            PROCESS_TABLE.get().mark_exited_by_abi_thread(abi_id, status as i64)
                .unwrap_or_else(|_| fail("Nebula process exit reconciliation"));
        }
    }
}

extern "sysv64" fn thread_exit(status: i32) -> ! {
    // The dispatcher switch contract requires IF=0 and no held scheduler lock.
    let _ = irq_save();
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    if let Some(abi_id) = IDENTITIES.with_ref(|identities| runtime.current_legacy_id(identities)) {
        if unsafe { PROCESS_TABLE.get().by_abi_thread(abi_id) }.is_some() {
            // Publish exit metadata only after the canonical scheduler accepts termination.
            // SAFETY: the static identity map is serialized and the trampoline runs with IF=0.
            if unsafe {
                runtime.exit_legacy_with_ptr(
                    IDENTITIES.as_mut_ptr(),
                    abi_id,
                    status,
                    record_process_exit,
                )
            }.is_err() {
                fail("Nebula returned process exit transition");
            }
        }
    }
    // SAFETY: invoked by the canonical trampoline on the exiting thread's own stack;
    // IF is disabled and the pinned slot/hooks remain installed.
    unsafe { dispatch::exit_current(&SLOT, status) }
}

fn build_user_space(ram_top: u64) {
    let blob_start = sym!(omni8_nebula_user_blob_start);
    let blob_end = sym!(omni8_nebula_user_blob_end);
    let blob_len = usize::try_from(blob_end - blob_start)
        .unwrap_or_else(|_| fail("Nebula user blob length"));
    if blob_len == 0 || blob_len > PAGE_SIZE as usize {
        fail("Nebula user blob size");
    }
    // SAFETY: the frame allocator is used only by this single-CPU boot path.
    let frames = unsafe { FRAMES.get() };
    let (code, stack) = match (frames.alloc(), frames.alloc()) {
        (Some(code), Some(stack)) => (code, stack),
        _ => fail("Nebula user frames"),
    };
    // SAFETY: allocated frames are identity-mapped RW; the source blob is kernel rodata.
    unsafe {
        core::ptr::write_bytes(code as *mut u8, 0, PAGE_SIZE as usize);
        core::ptr::write_bytes(stack as *mut u8, 0, PAGE_SIZE as usize);
        core::ptr::copy_nonoverlapping(blob_start as *const u8, code as *mut u8, blob_len);
    }
    let root = {
        let mut mem = Identity;
        let mut mapper = Mapper::new(&mut mem, frames, USER_WINDOW)
            .unwrap_or_else(|_| fail("Nebula user page-table root"));
        if build_kernel_map(&mut mapper, ram_top).is_err()
            || mapper.map_4k(USER_CODE, code, Perms::USER_RX).is_err()
            || mapper.map_4k(USER_STACK_BASE, stack, Perms::USER_RW).is_err()
        {
            fail("Nebula user mappings");
        }
        mapper.root()
    };
    if !register_address_space(7, root) {
        fail("Nebula user address-space registration");
    }
    USER_ROOT.store(root, Ordering::Release);
}

extern "C" fn user_mode_entry(_: u64) -> i32 {
    let frame = omni8::usermode::iret_frame(USER_CODE, USER_STACK_TOP, USER_WINDOW)
        .unwrap_or_else(|_| fail("Nebula ring-3 IRET frame"));
    // Keep the IRET frame on this scheduler-owned kernel stack; assembly consumes it
    // before switching RSP to the mapped CPL3 stack.
    // SAFETY: mappings, TSS.RSP0, per-CPU syscall stack and SYSCALL MSRs were installed.
    unsafe { omni8_enter_user(frame.as_ptr()) }
}

extern "C" fn worker(id: u64) -> i32 {
    for _ in 0..4 {
        // SAFETY: the BSP dispatcher is installed, pinned and owns this thread's stack.
        let was_enabled = irq_save();
        let yielded = unsafe { dispatch::yield_now(&SLOT) };
        irq_restore(was_enabled);
        if yielded.is_err() {
            fail("Nebula worker yield");
        }
    }
    COMPLETED.fetch_add(1, Ordering::AcqRel);
    id as i32
}

extern "C" fn idle(_: u64) -> ! {
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    loop {
        if COMPLETED.load(Ordering::Acquire) == 2 {
            let process = unsafe { PROCESS_TABLE.get().by_abi_thread(USER_PROCESS_ABI_ID) };
            if let Some(process) = process {
                match IDENTITIES.with_ref(|identities| {
                    runtime.lifecycle_legacy(identities, USER_PROCESS_ABI_ID)
                }) {
                    Ok(Some((State::Terminated, Some(42))))
                        if process.state() == ProcessState::Exited
                            && process.exit_status() == Some(42) =>
                    {
                        let mut reaped = [false; 3];
                        let count = IDENTITIES.with_mut(|identities| {
                            runtime.reap_terminated_legacy(identities, |id, status| {
                                match (id, status) {
                                    (1, 1) => reaped[0] = true,
                                    (2, 2) => reaped[1] = true,
                                    (USER_PROCESS_ABI_ID, 42) => reaped[2] = true,
                                    _ => {}
                                }
                            })
                        });
                        if count != 3 || !reaped.into_iter().all(|value| value)
                            || IDENTITIES.with_ref(|identities| !identities.is_empty())
                        {
                            fail("Nebula canonical thread stack/identity reaping");
                        }
                        // The canonical address-space teardown owns IPC capability cleanup.
                        let ipc_scheduler =
                            unsafe { CanonicalIpcScheduler::new(&runtime, IDENTITIES.as_mut_ptr()) };
                        IPC.cleanup_space_with_scheduler(7, &ipc_scheduler);

                        let root = USER_ROOT.load(Ordering::Acquire);
                        if root == 0 || !unregister_address_space(7, root)
                            || address_space_root(7).is_some()
                        {
                            fail("Nebula user address-space registry cleanup");
                        }
                        // Reclaim the process-owned user frames and page-table pages only after
                        // its canonical thread has terminated and its stack/identity was reaped.
                        let frames = unsafe { FRAMES.get() };
                        let mut mem = Identity;
                        let mapper = Mapper::from_root(&mut mem, frames, root, USER_WINDOW)
                            .unwrap_or_else(|_| fail("Nebula process teardown mapper"));
                        if mapper.destroy_owned_user_space().is_err() {
                            fail("Nebula process user-frame reclamation");
                        }
                        unsafe {
                            PROCESS_TABLE.get().mark_resources_reclaimed(process.pid())
                                .unwrap_or_else(|_| fail("Nebula process resource transition"));
                            PROCESS_TABLE.get().reap(process.pid())
                                .unwrap_or_else(|_| fail("Nebula process table reaping"));
                            if PROCESS_TABLE.get().process_count() != 0 {
                                fail("Nebula process table leaked records");
                            }
                        }
                        out!("NEBULA RUNTIME: canonical process exit, thread reaping, IPC cleanup and address-space reclamation passed\n");
                        finish(true);
                    }
                    Ok(Some((State::Terminated, Some(status)))) => {
                        out!("OMNI8 FAIL: Nebula ring-3 syscall exit status={}\n", status);
                        finish(false);
                    }
                    Ok(Some((State::Terminated, None))) => {
                        fail("Nebula ring-3 missing syscall exit status")
                    }
                    Err(_) => fail("Nebula ring-3 lifecycle query"),
                    _ => {}
                }
            }
        }
        // SAFETY: idle is the only context with no runnable work; interrupts wake it.
        unsafe { asm!("sti; hlt", options(nomem, nostack)) };
        // SAFETY: safe thread-context point; IRQ handlers only set the reschedule flag.
        let _ = unsafe { dispatch::preempt_point_irqsafe(&SLOT) };
    }
}

pub fn timer_tick() {
    if ACTIVE.load(Ordering::Acquire) {
        let _ = dispatch::tick(&SLOT);
    }
}

pub fn run(ram_top: u64, info_ptr: u64) -> ! {
    BOOT_INFO_PTR.store(info_ptr, Ordering::Release);
    BOOT_RAM_TOP.store(ram_top, Ordering::Release);
    // Enable architectural FXSAVE/FXRSTOR support before installing dispatcher hooks.
    let mut cr0: u64;
    let mut cr4: u64;
    // SAFETY: privileged control-register setup on the BSP before threads are started.
    unsafe {
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
        cr0 &= !(1 << 2); // EM=0
        cr0 |= 1 << 1;     // MP=1
        asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
        cr4 |= (1 << 9) | (1 << 10); // OSFXSR | OSXMMEXCPT
        asm!("mov cr4, {}", in(reg) cr4, options(nomem, nostack));
        asm!("fninit", options(nomem, nostack));
    }

    if !dispatch::install_hooks(&CPU_HOOKS) { fail("Nebula CPU hooks already installed"); }
    switch::install_hooks(first_run, thread_exit);

    let arena = unsafe { ARENA.get() };
    let base = arena.0.as_ptr() as u64;
    let len = ARENA_BYTES as u64;
    let mem = IdentityStackMemory::new(base, len)
        .unwrap_or_else(|| fail("Nebula stack arena range"));
    let pool = StackPool::new(base, len, STACK_BYTES, CEILING)
        .unwrap_or_else(|_| fail("Nebula canonical stack pool"));
    let config = Config {
        text_start: sym!(__text_start),
        text_end: sym!(__text_end),
        trampoline: switch::trampoline_address(),
    };
    let kernel = dispatch::Kernel::new(config, pool, mem)
        .unwrap_or_else(|_| fail("Nebula canonical dispatcher construction"));
    SLOT.install(kernel);
    // Install SYSCALL MSRs against the same per-CPU stack selected by switch_thread.
    unsafe { msr::init_syscall(PERCPU.get() as *mut PerCpu); }
    build_user_space(ram_top);
    let process_pid = unsafe {
        PROCESS_TABLE.get().reserve_init(7, USER_CODE, USER_STACK_TOP)
            .unwrap_or_else(|_| fail("Nebula initial process reservation"))
    };
    if process_pid != ProcessId::from_raw(1).unwrap_or_else(|| fail("Nebula initial PID")) {
        fail("Nebula initial process PID identity");
    }

    let idle_handle = SLOT.with(|kernel| {
        kernel.create_idle(idle as *const () as usize as u64, 0)
    }).unwrap_or_else(|_| fail("Nebula idle thread creation"));
    let _ = idle_handle;
    for id in 1..=2u32 {
        let params = ThreadParams {
            entry: worker as *const () as usize as u64,
            arg: id as u64,
            priority: Priority::new(4).unwrap_or_else(|_| fail("Nebula worker priority")),
        };
        // SAFETY: the identity map is static and only mutated here before any thread runs.
        let runtime = unsafe { SyscallRuntime::new(&SLOT) };
        IDENTITIES.with_mut(|identities| {
            runtime.create_legacy(identities, id, params, 0)
        }).unwrap_or_else(|_| fail("Nebula canonical worker registration"));
    }
    let user_params = ThreadParams {
        entry: user_mode_entry as *const () as usize as u64,
        arg: 0,
        priority: Priority::new(4).unwrap_or_else(|_| fail("Nebula user-thread priority")),
    };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    IDENTITIES.with_mut(|identities| {
        runtime.create_legacy(identities, USER_PROCESS_ABI_ID, user_params, 7)
    }).unwrap_or_else(|_| fail("Nebula canonical ring-3 process thread registration"));
    unsafe {
        PROCESS_TABLE.get().bind_abi_thread(process_pid, USER_PROCESS_ABI_ID)
            .unwrap_or_else(|_| fail("Nebula initial process identity binding"));
    }

    // Publish the immutable syscall view only after all legacy identities are bound.
    let binding = BINDING.initialize();
    binding.install_exit_hook(record_process_exit);
    install_nebula_syscall_binding(binding);
    install_syscall_hook(Some(nebula_ipc_syscall_dispatch));
    ACTIVE.store(true, Ordering::Release);

    let pic = timer::pic_sequence(0x20, 0x28, 0xFE, 0xFF)
        .unwrap_or_else(|_| fail("Nebula PIC sequence"));
    let pit = timer::pit_sequence(100)
        .unwrap_or_else(|_| fail("Nebula PIT sequence"));
    for (port, value) in pic.iter().chain(pit.iter()) { outb(*port, *value); }

    out!("NEBULA RUNTIME: canonical scheduler and syscall binding installed\n");
    // SAFETY: all hooks, stacks, per-CPU state and thread identities are published.
    unsafe { asm!("sti", options(nomem, nostack)) };
    // SAFETY: bootstrap context is not holding a lock and the canonical slot is pinned.
    if unsafe { dispatch::reschedule_irqsafe(&SLOT) }.is_err() {
        fail("Nebula initial dispatch");
    }
    fail("Nebula bootstrap unexpectedly resumed");
}
