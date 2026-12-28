//! Opt-in Nebula runtime for the Batch 8 x86-64 boot path.
//! It uses Nebula's canonical EUK scheduler/dispatcher and Batch 11 IPC,
//! process-lifecycle and service-supervision adapters. The legacy Batch 7
//! scheduler path remains available only for compatibility build variants.
use super::*;
use core::sync::atomic::{AtomicU16, AtomicU32};
use omni8::process::ProcessSink;
use omni8::nebula_address_space::OmniAddressSpaceBackend;
use omni8::nebula_memory_contract::{AddressSpaceBackend, FrameAddr, FrameRange, MemoryError, TlbInvalidator};
use omni8::process_table::{ProcessId, ProcessState, ProcessTable};

// Keep the ring-3 process ABI identity aligned with the user probe contract.
const USER_PROCESS_ABI_ID: u32 = 3;
const MAX_RUNTIME_MAPPINGS: usize = 128;
type NebulaAddressSpace<'a> = OmniAddressSpaceBackend<'a, Identity, FrameAllocator, MAX_RUNTIME_MAPPINGS>;

/// Batch 8 currently runs one CPU. Future SMP activation must replace this with a stable
/// snapshot from every online CPU before reclaiming any address-space page tables.
fn current_active_root_snapshot() -> [FrameAddr; 1] {
    let root = read_cr3() & omni8::paging::ADDR_MASK;
    [FrameAddr::new(root).unwrap_or_else(|_| fail("Nebula invalid active CR3 root"))]
}

/// Local x86 TLB invalidator for the current single-CPU Batch 8 runtime.
/// An inactive root needs no local invalidation; SMP must replace this with a shootdown
/// implementation that waits for every CPU in the address-space active mask.
pub struct LocalTlbInvalidator;

impl TlbInvalidator for LocalTlbInvalidator {
    fn invalidate_range(
        &mut self,
        root: FrameAddr,
        virtual_start: u64,
        pages: u64,
    ) -> Result<(), MemoryError> {
        if pages == 0 {
            return Err(MemoryError::ZeroLength);
        }
        if read_cr3() & omni8::paging::ADDR_MASK != root.get() {
            return Ok(());
        }
        for page in 0..pages {
            let offset = page
                .checked_mul(omni8::nebula_memory_contract::PAGE_SIZE)
                .ok_or(MemoryError::AddressOverflow)?;
            let address = virtual_start
                .checked_add(offset)
                .ok_or(MemoryError::AddressOverflow)?;
            // SAFETY: INVLPG invalidates the current CPU's translation for this virtual page.
            unsafe {
                core::arch::asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
            }
        }
        Ok(())
    }
}

/// Canonical runtime entry point for caller-owned region removal. The returned frames are
/// safe to release only after this function has completed local TLB invalidation.
pub fn unmap_user_region_with_local_tlb(
    mapper: &mut NebulaAddressSpace<'_>,
    virtual_address: u64,
) -> Result<FrameRange, MemoryError> {
    mapper.unmap_region_with_tlb(virtual_address, &mut LocalTlbInvalidator)
}
use crate::nebula_scheduler_core::{
    dispatch::{self, CpuHooks, KernelSlot},
    kstack::{GUARD_BYTES, StackPool},
    kthread::{Config, MemError, StackMemory, ThreadParams},
    omni::{LegacyThreadMap, SyscallRuntime},
    switch,
    thread::{Priority, State},
};
use omni_kernel7::{
    msr,
    sched::SpaceId,
    syscall::{
        NebulaSyscallBinding, PerCpu, SyscallFrame, install_nebula_syscall_binding,
        install_syscall_hook,
    },
};
use omni11::status as ipc_status;
use omni11::supervisor::{RestartPolicy, ServiceManifest, ServiceState, Supervisor};
use omni11::sys::{CanonicalIpcScheduler, IpcKernel, IpcUserMemory};

static IPC: IpcKernel<'static> = IpcKernel::new_canonical();
static PROCESS_TABLE: Global<ProcessTable> = Global::new(ProcessTable::new());
static SERVICE_SUPERVISOR: Global<Supervisor> = Global::new(Supervisor::new());
static SERVICE_SUPERVISION_STARTED: Global<bool> = Global::new(false);
static SERVICE_REGISTRY: Global<ServiceRegistry> = Global::new(ServiceRegistry::new());
// Address-space IDs have no generation field in SpaceId. Never recycle an ID during
// this boot: a stale scheduler/IPC reference must not alias a later process's page tables.
static NEXT_PROCESS_SPACE: AtomicU16 = AtomicU16::new(1);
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
    let info =
        unsafe { core::slice::from_raw_parts(info_ptr as *const u8, omni8::multiboot::INFO_BYTES) };
    let module =
        omni8::modules::find_named(info, ram_top, name, read_phys_u32, read_phys_u8).ok()?;
    let length = usize::try_from(module.len()).ok()?;
    if length == 0 {
        return None;
    }
    Some((module.start, length))
}

struct NebulaIpcMemory;

impl NebulaIpcMemory {
    fn validated_root(space: SpaceId, addr: u64, len: usize, write: bool) -> Option<u64> {
        let root = address_space_root(space)?;
        // Authorize only against the page tables currently loaded for this canonical thread.
        if read_cr3() != root {
            return None;
        }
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
            let count = core::cmp::min(PAGE_SIZE - (current & (PAGE_SIZE - 1)), end - current);
            if mapping
                .phys
                .checked_add(count)
                .is_none_or(|physical_end| physical_end > CEILING)
            {
                return None;
            }
            current += count;
        }
        Some(root)
    }

    fn copy_in(space: SpaceId, addr: u64, bytes: &mut [u8]) -> Result<(), i64> {
        let root =
            Self::validated_root(space, addr, bytes.len(), false).ok_or(ipc_status::FAULT)?;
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
    if frame.is_null() {
        return;
    }
    // SAFETY: the SYSCALL stub owns this frame exclusively for this invocation.
    let frame = unsafe { &mut *frame };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    let caller = IDENTITIES.with_ref(|identities| runtime.current_legacy_id(identities));
    let Some(caller) = caller else {
        frame.rax = ipc_status::INVALID_STATE as u64;
        return;
    };
    let space = IDENTITIES.with_ref(|identities| {
        runtime
            .address_space_of_legacy(identities, caller)
            .ok()
            .flatten()
    });
    let Some(space) = space else {
        frame.rax = ipc_status::INVALID_STATE as u64;
        return;
    };
    match frame.rax {
        SYS_PROCESS_SPAWN => {
            frame.rax = process_spawn_syscall(caller, space, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_PROCESS_WAIT => {
            frame.rax = process_wait_syscall(caller, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_SERVICE_SUPERVISE => {
            frame.rax = service_supervise_syscall(caller, space, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_SERVICE_HEARTBEAT => {
            frame.rax = service_heartbeat_syscall(caller, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_SERVICE_STOP_POLL => {
            frame.rax = service_stop_poll_syscall(caller, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_SERVICE_STOP_ACK => {
            frame.rax = service_stop_ack_syscall(caller, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_CONSOLE_WRITE => {
            frame.rax = console_write_syscall(space, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        SYS_CONSOLE_READ => {
            frame.rax = console_read_syscall(space, frame) as u64;
            let _ = unsafe { runtime.preempt_point() };
            return;
        }
        _ => {}
    }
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
    const fn new() -> Self {
        Self(UnsafeCell::new(LegacyThreadMap::new()))
    }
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
static PERCPU: Global<PerCpu> = Global::new(PerCpu {
    kernel_rsp: 0,
    user_rsp: 0,
});
static RESCHED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static COMPLETED: AtomicU32 = AtomicU32::new(0);
static USER_ROOT: AtomicU64 = AtomicU64::new(0);
static USER_ENTRY: AtomicU64 = AtomicU64::new(0);
struct BindingCell(
    UnsafeCell<core::mem::MaybeUninit<NebulaSyscallBinding<THREADS, IdentityStackMemory>>>,
);
unsafe impl Sync for BindingCell {}
impl BindingCell {
    const fn new() -> Self {
        Self(UnsafeCell::new(core::mem::MaybeUninit::uninit()))
    }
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
        Some(Self {
            base,
            end: base.checked_add(len)?,
        })
    }
    fn range(&self, addr: u64, len: usize) -> Option<*mut u8> {
        let end = addr.checked_add(len as u64)?;
        if addr < self.base || end > self.end {
            return None;
        }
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
        if enabled {
            asm!("sti", options(nomem, nostack));
        } else {
            asm!("cli", options(nomem, nostack));
        }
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

fn switch_thread(handle: crate::nebula_scheduler_core::thread::Handle, stack_top: u64, space: u16) {
    let root = address_space_root(space)
        .unwrap_or_else(|| fail("Nebula switch selected an unregistered address space"));
    out!("NEBULA SWITCH: space={} root={:#x} stack={:#x}\n", space, root, stack_top);
    if read_cr3() != root {
        write_cr3(root);
    }
    // SAFETY: switch hook runs on the BSP with IF=0 and the TSS/per-CPU objects are static.
    unsafe {
        let tss = TSS.get().as_mut().map(|t| t.0.set_rsp0(stack_top));
        if !matches!(tss, Some(Ok(()))) {
            fail("Nebula switch TSS.RSP0");
        }
        PERCPU.get().kernel_rsp = stack_top;
    }
}

extern "sysv64" fn first_run() {
    let previous = SLOT
        .with(|kernel| kernel.complete_switch_prev())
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
            let pid = PROCESS_TABLE
                .get()
                .mark_exited_by_abi_thread(abi_id, status as i64)
                .unwrap_or_else(|_| fail("Nebula process exit reconciliation"));
            let init = ProcessId::from_raw(1).unwrap_or_else(|| fail("Nebula init PID"));
            if pid == init {
                PROCESS_TABLE
                    .get()
                    .mark_children_orphaned(pid)
                    .unwrap_or_else(|_| fail("Nebula init orphan marking"));
            } else {
                PROCESS_TABLE
                    .get()
                    .reparent_children(pid, init)
                    .unwrap_or_else(|_| fail("Nebula orphan reparenting"));
            }
        }
    }
}

extern "sysv64" fn thread_exit(status: i32) -> ! {
    out!("NEBULA THREAD EXIT: status={}\\n", status);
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
            }
            .is_err()
            {
                fail("Nebula returned process exit transition");
            }
        }
    }
    // SAFETY: invoked by the canonical trampoline on the exiting thread's own stack;
    // IF is disabled and the pinned slot/hooks remain installed.
    unsafe { dispatch::exit_current(&SLOT, status) }
}

#[cfg(any(
    nebula_process_test,
    nebula_supervision_test,
    nebula_graceful_stop_test,
    nebula_multi_service_test,
    nebula_native_init
))]
fn build_user_space(ram_top: u64) -> (u64, u64) {
    let (module_start, module_len) = boot_module_range(b"omni-init")
        .unwrap_or_else(|| fail("Nebula process test init module missing"));
    // SAFETY: the Multiboot module range was validated against ram_top and the identity map.
    let bytes = unsafe { core::slice::from_raw_parts(module_start as *const u8, module_len) };
    let image = omni8::elf::parse(bytes, USER_WINDOW.start, USER_WINDOW.end)
        .unwrap_or_else(|_| fail("Nebula process test init ELF invalid"));
    let stack_top = USER_WINDOW.end - PAGE_SIZE;
    let frames = unsafe { FRAMES.get() };
    let mut mem = Identity;
    let mut mapper = NebulaAddressSpace::create(&mut mem, frames, USER_WINDOW)
        .unwrap_or_else(|_| fail("Nebula process test init root"));
    if build_kernel_map(&mut mapper, ram_top).is_err() {
        if mapper.destroy_tables_checked(&current_active_root_snapshot()).is_err() {
            fail("Nebula process test init map rollback");
        }
        fail("Nebula process test init kernel map");
    }
    let mut sink = NebulaProcessSink::new(mapper, 7);
    let loaded = match omni8::process::load_process(
        bytes,
        USER_WINDOW,
        stack_top,
        CHILD_STACK_PAGES,
        &mut sink,
    ) {
        Ok(image) => image,
        Err(_) => {
            sink.abort();
            fail("Nebula process test init load");
        }
    };
    let root = sink
        .root()
        .unwrap_or_else(|| fail("Nebula process test init root missing"));
    if !sink.published || loaded.entry != image.entry {
        sink.abort();
        fail("Nebula process test init publication");
    }
    drop(sink);
    USER_ENTRY.store(loaded.entry, Ordering::Release);
    USER_ROOT.store(root, Ordering::Release);
    (loaded.entry, loaded.stack_pointer)
}

#[cfg(not(any(
    nebula_process_test,
    nebula_supervision_test,
    nebula_graceful_stop_test,
    nebula_multi_service_test,
    nebula_native_init
)))]
fn build_user_space(ram_top: u64) -> (u64, u64) {
    let blob_start = sym!(omni8_nebula_user_blob_start);
    let blob_end = sym!(omni8_nebula_user_blob_end);
    let blob_len =
        usize::try_from(blob_end - blob_start).unwrap_or_else(|_| fail("Nebula user blob length"));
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
        let mut mapper = NebulaAddressSpace::create(&mut mem, frames, USER_WINDOW)
            .unwrap_or_else(|_| fail("Nebula user page-table root"));
        if build_kernel_map(&mut mapper, ram_top).is_err()
            || mapper.map_4k(USER_CODE, code, Perms::USER_RX).is_err()
            || mapper
                .map_4k(USER_STACK_BASE, stack, Perms::USER_RW)
                .is_err()
        {
            fail("Nebula user mappings");
        }
        mapper.root()
    };
    if !register_address_space(7, root) {
        fail("Nebula user address-space registration");
    }
    USER_ENTRY.store(USER_CODE, Ordering::Release);
    USER_ROOT.store(root, Ordering::Release);
    (USER_CODE, USER_STACK_TOP)
}

extern "C" fn user_mode_entry(abi_id: u64) -> i32 {
    let process = unsafe { PROCESS_TABLE.get().by_abi_thread(abi_id as u32) }
        .unwrap_or_else(|| fail("Nebula ring-3 process record missing"));
    out!("NEBULA USER ENTRY: abi={} pid={} space={} entry={:#x} stack={:#x}\n", abi_id, process.pid().raw(), process.address_space(), process.entry(), process.stack_pointer());
    let frame = omni8::usermode::iret_frame(process.entry(), process.stack_pointer(), USER_WINDOW)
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

fn reap_orphaned_children() {
    let init = ProcessId::from_raw(1).unwrap_or_else(|| fail("Nebula init PID"));
    loop {
        let Some(orphan) = (unsafe { PROCESS_TABLE.get().first_orphaned_exited_child(init) })
        else {
            break;
        };
        let pid = orphan.pid();
        let abi_id = orphan
            .abi_thread_id()
            .unwrap_or_else(|| fail("Nebula orphan ABI identity missing"));
        let status = orphan
            .exit_status()
            .unwrap_or_else(|| fail("Nebula orphan exit status missing"));
        let resources = unsafe {
            PROCESS_RESOURCES
                .get()
                .iter()
                .flatten()
                .find(|resource| resource.pid == pid)
                .copied()
        }
        .unwrap_or_else(|| fail("Nebula orphan resource record missing"));
        let runtime = unsafe { SyscallRuntime::new(&SLOT) };
        let ipc_scheduler =
            unsafe { CanonicalIpcScheduler::new(&runtime, IDENTITIES.as_mut_ptr()) };
        IPC.cleanup_space_with_scheduler(resources.space, &ipc_scheduler);
        let reaped = IDENTITIES.with_mut(|ids| runtime.reap_terminated_legacy_id(ids, abi_id));
        if reaped != Some(status as i32) {
            fail("Nebula orphan canonical thread reaping");
        }
        if !unregister_address_space(resources.space, resources.root)
            || address_space_root(resources.space).is_some()
        {
            fail("Nebula orphan address-space unregister");
        }
        let frames = unsafe { FRAMES.get() };
        let mut mem = Identity;
        let mapper = NebulaAddressSpace::from_root(&mut mem, frames, resources.root, USER_WINDOW)
            .unwrap_or_else(|_| fail("Nebula orphan teardown mapper"));
        if mapper.destroy_owned_user_space_checked(&current_active_root_snapshot()).is_err() {
            fail("Nebula orphan frame reclamation");
        }
        unsafe {
            PROCESS_TABLE
                .get()
                .mark_resources_reclaimed(pid)
                .unwrap_or_else(|_| fail("Nebula orphan resource lifecycle"));
            PROCESS_TABLE
                .get()
                .reap(pid)
                .unwrap_or_else(|_| fail("Nebula orphan process record reap"));
        }
        if take_process_resources(pid).is_none() {
            fail("Nebula orphan resource registry removal");
        }
    }
}

extern "C" fn idle(_: u64) -> ! {
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    loop {
        reap_orphaned_children();
        if COMPLETED.load(Ordering::Acquire) == 2 {
            let process = unsafe { PROCESS_TABLE.get().by_abi_thread(USER_PROCESS_ABI_ID) };
            if let Some(process) = process {
                match IDENTITIES.with_ref(|identities| {
                    runtime.lifecycle_legacy(identities, USER_PROCESS_ABI_ID)
                }) {
                    Ok(Some((State::Terminated, Some(42))))
                        if process.state() == ProcessState::Exited
                            && process.exit_status() == Some(42)
                            && unsafe { PROCESS_TABLE.get().child_count(process.pid()) == 0 } =>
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
                        if count != 3
                            || !reaped.into_iter().all(|value| value)
                            || IDENTITIES.with_ref(|identities| !identities.is_empty())
                        {
                            fail("Nebula canonical thread stack/identity reaping");
                        }
                        // The canonical address-space teardown owns IPC capability cleanup.
                        let ipc_scheduler = unsafe {
                            CanonicalIpcScheduler::new(&runtime, IDENTITIES.as_mut_ptr())
                        };
                        IPC.cleanup_space_with_scheduler(7, &ipc_scheduler);

                        let root = USER_ROOT.load(Ordering::Acquire);
                        if root == 0
                            || !unregister_address_space(7, root)
                            || address_space_root(7).is_some()
                        {
                            fail("Nebula user address-space registry cleanup");
                        }
                        // Reclaim the process-owned user frames and page-table pages only after
                        // its canonical thread has terminated and its stack/identity was reaped.
                        let frames = unsafe { FRAMES.get() };
                        let mut mem = Identity;
                        let mapper = NebulaAddressSpace::from_root(&mut mem, frames, root, USER_WINDOW)
                            .unwrap_or_else(|_| fail("Nebula process teardown mapper"));
                        if mapper.destroy_owned_user_space_checked(&current_active_root_snapshot()).is_err() {
                            fail("Nebula process user-frame reclamation");
                        }
                        unsafe {
                            PROCESS_TABLE
                                .get()
                                .mark_resources_reclaimed(process.pid())
                                .unwrap_or_else(|_| fail("Nebula process resource transition"));
                            PROCESS_TABLE
                                .get()
                                .reap(process.pid())
                                .unwrap_or_else(|_| fail("Nebula process table reaping"));
                            if PROCESS_TABLE.get().process_count() != 0 {
                                fail("Nebula process table leaked records");
                            }
                        }
                        #[cfg(nebula_process_test)]
                        out!("NEBULA PROCESS: spawn/wait/reap passed\n");
                        #[cfg(nebula_supervision_test)]
                        out!("NEBULA SERVICE: supervision/heartbeat/restart/reap passed\n");
                        #[cfg(nebula_graceful_stop_test)]
                        out!("NEBULA SERVICE: graceful stop request/ack/reap passed\n");
                        #[cfg(nebula_multi_service_test)]
                        out!("NEBULA SERVICE: multi-service dependency shutdown/reap passed\n");
                        out!(
                            "NEBULA RUNTIME: canonical process exit, thread reaping, IPC cleanup and address-space reclamation passed\n"
                        );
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

const SYS_PROCESS_SPAWN: u64 = 0x1F9;
const SYS_PROCESS_WAIT: u64 = 0x1FA;
const SYS_SERVICE_SUPERVISE: u64 = 0x1FB;
const SYS_SERVICE_HEARTBEAT: u64 = 0x1FC;
const SYS_SERVICE_STOP_POLL: u64 = 0x1FD;
const SYS_SERVICE_STOP_ACK: u64 = 0x1FE;
const SYS_CONSOLE_WRITE: u64 = 0x200;
const SYS_CONSOLE_READ: u64 = 0x201;
const CONSOLE_IO_MAX: usize = 256;
const SERVICE_NAME: &[u8] = b"omni-service";
const SERVICE_HEALTH_TIMEOUT: u64 = 20;
const MAX_RUNTIME_SERVICES: usize = 8;

#[derive(Clone, Copy)]
struct ServiceSpec {
    name: &'static [u8],
    module: &'static [u8],
    dependencies: &'static [&'static [u8]],
}

#[derive(Clone, Copy)]
struct RuntimeServiceEntry {
    spec: ServiceSpec,
    pid: u32,
}

struct ServiceRegistry {
    entries: [Option<RuntimeServiceEntry>; MAX_RUNTIME_SERVICES],
    len: usize,
}

impl ServiceRegistry {
    const fn new() -> Self {
        Self {
            entries: [None; MAX_RUNTIME_SERVICES],
            len: 0,
        }
    }

    fn install(&mut self, specs: &[ServiceSpec]) -> bool {
        if self.len != 0 || specs.is_empty() || specs.len() > MAX_RUNTIME_SERVICES {
            return false;
        }
        for spec in specs.iter().copied() {
            if spec.name.is_empty()
                || spec.module.is_empty()
                || !omni8::process::valid_module_name(spec.module)
                || self.entries[..self.len]
                    .iter()
                    .flatten()
                    .any(|entry| entry.spec.name == spec.name)
            {
                return false;
            }
            self.entries[self.len] = Some(RuntimeServiceEntry { spec, pid: 0 });
            self.len += 1;
        }
        true
    }

    fn spec_by_name(&self, name: &[u8]) -> Option<ServiceSpec> {
        self.entries[..self.len]
            .iter()
            .flatten()
            .find(|entry| entry.spec.name == name)
            .map(|entry| entry.spec)
    }

    fn spec_by_pid(&self, pid: u32) -> Option<ServiceSpec> {
        if pid == 0 {
            return None;
        }
        self.entries[..self.len]
            .iter()
            .flatten()
            .find(|entry| entry.pid == pid)
            .map(|entry| entry.spec)
    }

    fn pid_by_name(&self, name: &[u8]) -> Option<u32> {
        self.entries[..self.len]
            .iter()
            .flatten()
            .find(|entry| entry.spec.name == name)
            .map(|entry| entry.pid)
    }

    fn set_pid(&mut self, name: &[u8], pid: u32) -> bool {
        let Some(entry) = self.entries[..self.len]
            .iter_mut()
            .flatten()
            .find(|entry| entry.spec.name == name)
        else {
            return false;
        };
        if pid == 0 || entry.pid != 0 {
            return false;
        }
        entry.pid = pid;
        true
    }

    fn clear_pid(&mut self, name: &[u8], pid: u32) -> bool {
        let Some(entry) = self.entries[..self.len]
            .iter_mut()
            .flatten()
            .find(|entry| entry.spec.name == name)
        else {
            return false;
        };
        if pid == 0 || entry.pid != pid {
            return false;
        }
        entry.pid = 0;
        true
    }

    fn snapshot(&self) -> [Option<RuntimeServiceEntry>; MAX_RUNTIME_SERVICES] {
        self.entries
    }
}

const NO_DEPENDENCIES: &[&[u8]] = &[];
#[cfg(nebula_multi_service_test)]
const NETWORK_DEPENDENCIES: &[&[u8]] = &[b"network"];
#[cfg(nebula_multi_service_test)]
const MIDDLEWARE_DEPENDENCIES: &[&[u8]] = &[b"middleware"];

#[cfg(nebula_multi_service_test)]
const SERVICE_SPECS: &[ServiceSpec] = &[
    ServiceSpec {
        name: b"network",
        module: b"network",
        dependencies: NO_DEPENDENCIES,
    },
    ServiceSpec {
        name: b"middleware",
        module: b"middleware",
        dependencies: NETWORK_DEPENDENCIES,
    },
    ServiceSpec {
        name: b"app",
        module: b"app",
        dependencies: MIDDLEWARE_DEPENDENCIES,
    },
];

#[cfg(not(nebula_multi_service_test))]
const SERVICE_SPECS: &[ServiceSpec] = &[ServiceSpec {
    name: SERVICE_NAME,
    module: SERVICE_NAME,
    dependencies: NO_DEPENDENCIES,
}];
const SERVICE_MAX_RESTARTS: u8 = 2;
const SERVICE_INITIAL_BACKOFF: u64 = 2;
const SERVICE_MAX_BACKOFF: u64 = 4;
const ABNORMAL_EXIT_STATUS: i64 = -128;
const CHILD_STACK_PAGES: u64 = 2;
const MAX_PROCESS_PAGES: usize = 256;
const CHILD_ABI_PREFIX: u32 = 0xA502_0000;

#[derive(Clone, Copy)]
struct ProcessResources {
    pid: ProcessId,
    abi_id: u32,
    space: u16,
    root: u64,
}
static PROCESS_RESOURCES: Global<[Option<ProcessResources>; omni8::process_table::MAX_PROCESSES]> =
    Global::new([None; omni8::process_table::MAX_PROCESSES]);

struct NebulaProcessSink<'a> {
    mapper: Option<NebulaAddressSpace<'a>>,
    space: u16,
    pages: usize,
    published: bool,
}
impl<'a> NebulaProcessSink<'a> {
    fn new(mapper: NebulaAddressSpace<'a>, space: u16) -> Self {
        Self {
            mapper: Some(mapper),
            space,
            pages: 0,
            published: false,
        }
    }
    fn root(&self) -> Option<u64> {
        self.mapper.as_ref().map(|mapper| mapper.root())
    }
    fn abort_transaction(&mut self) {
        let Some(mapper) = self.mapper.take() else {
            return;
        };
        if self.published {
            if !unregister_address_space(self.space, mapper.root()) {
                fail("Nebula child address-space rollback");
            }
            self.published = false;
        }
        if mapper.destroy_owned_user_space_checked(&current_active_root_snapshot()).is_err() {
            fail("Nebula child memory rollback");
        }
        self.pages = 0;
    }
}
impl omni8::elf::PageSink for NebulaProcessSink<'_> {
    fn map_page(&mut self, virtual_page: u64, flags: u32) -> Option<&mut [u8; PAGE_SIZE as usize]> {
        if self.pages >= MAX_PROCESS_PAGES {
            return None;
        }
        let perms = Perms {
            write: flags & 2 != 0,
            exec: flags & 1 != 0,
            user: true,
        };
        let phys = self
            .mapper
            .as_mut()?
            .map_allocated_4k(virtual_page, perms)
            .ok()?;
        self.pages += 1;
        // SAFETY: this frame was allocated exclusively for this unpublished address space,
        // and the kernel identity map covers allocator-managed physical RAM.
        Some(unsafe { &mut *(phys as *mut [u8; PAGE_SIZE as usize]) })
    }
}
impl omni8::process::ProcessSink for NebulaProcessSink<'_> {
    fn begin(&mut self) -> bool {
        self.mapper.is_some() && !self.published && self.pages == 0
    }
    fn commit(&mut self, _entry: u64, _stack_pointer: u64) -> bool {
        let Some(root) = self.root() else {
            return false;
        };
        if register_address_space(self.space, root) {
            self.published = true;
            true
        } else {
            false
        }
    }
    fn abort(&mut self) {
        self.abort_transaction();
    }
}

fn reserve_process_resource_slot() -> bool {
    unsafe { PROCESS_RESOURCES.get().iter().any(Option::is_none) }
}
fn remember_process_resources(resource: ProcessResources) -> bool {
    let slots = unsafe { PROCESS_RESOURCES.get() };
    if slots
        .iter()
        .flatten()
        .any(|old| old.pid == resource.pid || old.space == resource.space)
    {
        return false;
    }
    let Some(slot) = slots.iter_mut().find(|slot| slot.is_none()) else {
        return false;
    };
    *slot = Some(resource);
    true
}
fn allocate_process_space() -> Option<u16> {
    loop {
        let space = NEXT_PROCESS_SPACE.fetch_add(1, Ordering::AcqRel);
        if space >= 16 {
            return None;
        }
        // Space 7 belongs to PID 1 in the opt-in runtime. Skipped IDs are intentionally
        // burned rather than returned to the pool; this prevents ABA reuse after reaping.
        if address_space_root(space).is_none() {
            return Some(space);
        }
    }
}
fn take_process_resources(pid: ProcessId) -> Option<ProcessResources> {
    let slots = unsafe { PROCESS_RESOURCES.get() };
    let slot = slots
        .iter_mut()
        .find(|slot| slot.is_some_and(|item| item.pid == pid))?;
    slot.take()
}

fn service_heartbeat_syscall(caller: u32, frame: &SyscallFrame) -> i64 {
    if frame.rdi != 0
        || frame.rsi != 0
        || frame.rdx != 0
        || frame.r10 != 0
        || frame.r8 != 0
        || frame.r9 != 0
    {
        return -1;
    }
    let Some(process) = (unsafe { PROCESS_TABLE.get().by_abi_thread(caller) }) else {
        return -3;
    };
    if !matches!(
        process.state(),
        ProcessState::Runnable | ProcessState::Running | ProcessState::Blocked
    ) {
        return -3;
    }
    let pid = process.pid().raw();
    let Some(spec) = (unsafe { SERVICE_REGISTRY.get().spec_by_pid(pid) }) else {
        return -3;
    };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    match unsafe {
        SERVICE_SUPERVISOR
            .get()
            .heartbeat(spec.name, pid, runtime.now())
    } {
        Ok(()) => 0,
        Err(_) => -3,
    }
}

/// Authenticated service control poll. Only a process currently registered in the
/// bounded runtime registry may observe its dependency-aware stop request.
fn service_stop_poll_syscall(caller: u32, frame: &SyscallFrame) -> i64 {
    if frame.rdi != 0
        || frame.rsi != 0
        || frame.rdx != 0
        || frame.r10 != 0
        || frame.r8 != 0
        || frame.r9 != 0
    {
        return -1;
    }
    let Some(process) = (unsafe { PROCESS_TABLE.get().by_abi_thread(caller) }) else {
        return -3;
    };
    let pid = process.pid().raw();
    if !matches!(
        process.state(),
        ProcessState::Runnable | ProcessState::Running
    ) {
        return -3;
    }
    let Some(spec) = (unsafe { SERVICE_REGISTRY.get().spec_by_pid(pid) }) else {
        return -3;
    };
    match unsafe { SERVICE_SUPERVISOR.get().stop_requested(spec.name, pid) } {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(_) => -3,
    }
}

/// Acknowledgement is accepted only from the registered service PID while its stop
/// transaction is outstanding. The PID remains owned until normal exit and canonical reap.
fn service_stop_ack_syscall(caller: u32, frame: &SyscallFrame) -> i64 {
    if frame.rdi != 0
        || frame.rsi != 0
        || frame.rdx != 0
        || frame.r10 != 0
        || frame.r8 != 0
        || frame.r9 != 0
    {
        return -1;
    }
    let Some(process) = (unsafe { PROCESS_TABLE.get().by_abi_thread(caller) }) else {
        return -3;
    };
    let pid = process.pid().raw();
    if !matches!(
        process.state(),
        ProcessState::Runnable | ProcessState::Running
    ) {
        return -3;
    }
    let Some(spec) = (unsafe { SERVICE_REGISTRY.get().spec_by_pid(pid) }) else {
        return -3;
    };
    match unsafe { SERVICE_SUPERVISOR.get().stop_acknowledged(spec.name, pid) } {
        Ok(()) => 0,
        Err(_) => -3,
    }
}

fn reap_supervised_child(
    runtime: &SyscallRuntime<'static, THREADS, IdentityStackMemory>,
    parent_pid: ProcessId,
    child_pid: ProcessId,
    child_abi: u32,
    status: i64,
) -> bool {
    let Some(child) = (unsafe { PROCESS_TABLE.get().by_pid(child_pid) }) else {
        return false;
    };
    if child.parent() != Some(parent_pid) || child.state() != ProcessState::Exited {
        return false;
    }
    let recorded_status = match unsafe { PROCESS_TABLE.get().peek_wait(parent_pid, child_pid) } {
        Ok(recorded) => recorded,
        Err(_) => return false,
    };
    let Some(resources) = (unsafe {
        PROCESS_RESOURCES
            .get()
            .iter()
            .flatten()
            .find(|resource| resource.pid == child_pid)
            .copied()
    }) else {
        return false;
    };

    // PID 1 owns the init image for the entire supervision transaction. Protect
    // its registered root by identity; do not assume a fixture-specific ELF entry VA.
    let init_root = USER_ROOT.load(Ordering::Acquire);
    if init_root == 0 || resources.root == init_root || address_space_root(7) != Some(init_root) {
        out!(
            "NEBULA SUPERVISOR: refusing unsafe child teardown pid={} child_root={:#x} init_root={:#x} registered={:?}\\n",
            child_pid.raw(),
            resources.root,
            init_root,
            address_space_root(7)
        );
        return false;
    }

    let joined =
        unsafe { runtime.join_legacy_ptr(IDENTITIES.as_mut_ptr(), USER_PROCESS_ABI_ID, child_abi) };
    if !matches!(joined, Ok(Some(_))) {
        return false;
    }

    // join may block and switch stacks. Validate the resumed caller and its actual
    // address space only after it returns; a pre-join CR3 check proves nothing.
    let current_abi = IDENTITIES.with_ref(|ids| runtime.current_legacy_id(ids));
    if current_abi != Some(USER_PROCESS_ABI_ID) {
        return false;
    }
    let active_space = SLOT.with(|kernel| {
        let current = kernel.sched().current()?;
        kernel.sched().address_space_of(current).ok()
    });
    let Some(active_space) = active_space else {
        return false;
    };
    if active_space != 7 || address_space_root(active_space) != Some(init_root) {
        return false;
    }
    if read_cr3() != init_root {
        write_cr3(init_root);
    }
    if read_cr3() == resources.root {
        return false;
    }
    if recorded_status != status
        || unsafe { PROCESS_TABLE.get().commit_wait(parent_pid, child_pid) }.is_err()
    {
        return false;
    }
    let ipc_scheduler = unsafe { CanonicalIpcScheduler::new(runtime, IDENTITIES.as_mut_ptr()) };
    IPC.cleanup_space_with_scheduler(resources.space, &ipc_scheduler);
    let reaped = IDENTITIES.with_mut(|ids| runtime.reap_terminated_legacy_id(ids, child_abi));
    if reaped != Some(status as i32) {
        return false;
    }
    if !unregister_address_space(resources.space, resources.root)
        || address_space_root(resources.space).is_some()
    {
        return false;
    }
    let frames = unsafe { FRAMES.get() };
    let mut mem = Identity;
    let mapper = match NebulaAddressSpace::from_root(&mut mem, frames, resources.root, USER_WINDOW) {
        Ok(mapper) => mapper,
        Err(_) => return false,
    };
    if mapper.destroy_owned_user_space_checked(&current_active_root_snapshot()).is_err() {
        return false;
    }
    if address_space_root(7) != Some(init_root) {
        fail("Nebula child teardown damaged PID 1 address-space registration");
    }
    unsafe {
        if PROCESS_TABLE
            .get()
            .mark_resources_reclaimed(child_pid)
            .is_err()
            || PROCESS_TABLE.get().reap(child_pid).is_err()
        {
            return false;
        }
    }
    take_process_resources(child_pid).is_some()
}

/// PID 1 installs a bounded static service manifest and supervises every service
/// through canonical spawn, exit, join, IPC cleanup, address-space teardown and reap.
fn service_supervise_syscall(caller: u32, parent_space: SpaceId, frame: &SyscallFrame) -> i64 {
    if caller != USER_PROCESS_ABI_ID
        || frame.rdi == 0
        || frame.rsi == 0
        || frame.rsi > omni8::process::MAX_MODULE_NAME as u64
        || frame.rdx != 0
        || frame.r10 != 0
        || frame.r8 != 0
        || frame.r9 != 0
    {
        return -1;
    }
    let Some(parent) = (unsafe { PROCESS_TABLE.get().by_abi_thread(caller) }) else {
        return -3;
    };
    if parent.pid() != ProcessId::from_raw(1).unwrap_or_else(|| fail("Nebula init PID"))
        || parent.address_space() != parent_space
        || !matches!(
            parent.state(),
            ProcessState::Runnable | ProcessState::Running | ProcessState::Blocked
        )
    {
        return -3;
    }
    let mut requested = [0u8; omni8::process::MAX_MODULE_NAME];
    if NebulaIpcMemory::copy_in(
        parent_space,
        frame.rdi,
        &mut requested[..frame.rsi as usize],
    )
    .is_err()
    {
        return -32;
    }
    if &requested[..frame.rsi as usize] != SERVICE_NAME
        || unsafe { *SERVICE_SUPERVISION_STARTED.get() }
    {
        return -1;
    }

    if !unsafe { SERVICE_REGISTRY.get().install(SERVICE_SPECS) } {
        return -17;
    }
    for spec in SERVICE_SPECS.iter().copied() {
        let restart = if cfg!(nebula_multi_service_test) {
            RestartPolicy::Never
        } else {
            RestartPolicy::OnFailure {
                max_restarts: SERVICE_MAX_RESTARTS,
                initial_backoff: SERVICE_INITIAL_BACKOFF,
                max_backoff: SERVICE_MAX_BACKOFF,
            }
        };
        let manifest = ServiceManifest {
            name: spec.name,
            dependencies: spec.dependencies,
            restart,
            health_timeout_ticks: SERVICE_HEALTH_TIMEOUT,
            shutdown_timeout_ticks: SERVICE_HEALTH_TIMEOUT,
        };
        if unsafe { SERVICE_SUPERVISOR.get().add(manifest) }.is_err() {
            return -17;
        }
    }
    if unsafe { SERVICE_SUPERVISOR.get().start_order() }.is_err() {
        return -17;
    }
    unsafe {
        *SERVICE_SUPERVISION_STARTED.get() = true;
    }
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    let parent_pid = parent.pid();

    loop {
        let now = runtime.now();

        // Start every dependency-ready service. The supervisor's topological policy
        // guarantees providers are running before their dependents are admitted.
        loop {
            let next = unsafe { SERVICE_SUPERVISOR.get().next_startable(now) };
            let Some(name) = next else {
                break;
            };
            let Some(spec) = (unsafe { SERVICE_REGISTRY.get().spec_by_name(name.as_bytes()) })
            else {
                return -17;
            };
            let raw_pid = process_spawn_named(caller, parent_space, spec.module);
            if raw_pid <= 0 {
                out!(
                    "NEBULA SUPERVISOR: spawn failed for {} status {}\n",
                    core::str::from_utf8(spec.name).unwrap_or("service"),
                    raw_pid
                );
                return raw_pid;
            }
            let pid = raw_pid as u32;
            if unsafe { SERVICE_SUPERVISOR.get().mark_started(spec.name, pid, now) }.is_err()
                || !unsafe { SERVICE_REGISTRY.get().set_pid(spec.name, pid) }
            {
                return -17;
            }
            out!(
                "NEBULA SUPERVISOR: started {} PID {}\n",
                core::str::from_utf8(spec.name).unwrap_or("service"),
                pid
            );
        }

        #[cfg(nebula_graceful_stop_test)]
        if unsafe { SERVICE_SUPERVISOR.get().state(SERVICE_NAME) } == Ok(ServiceState::Healthy) {
            // Exercise the stop ABI after the service reports healthy. The process must
            // poll, clean up, acknowledge, exit and be canonically reaped.
            let _ = unsafe { SERVICE_SUPERVISOR.get().next_stop(now) };
        }

        // Reconcile every registered service, not a single global SERVICE_PID. A child
        // is removed from the registry only after its canonical resources are reaped.
        let snapshot = unsafe { SERVICE_REGISTRY.get().snapshot() };
        for item in snapshot.iter().flatten().copied() {
            if item.pid == 0 {
                continue;
            }
            let Some(pid) = ProcessId::from_raw(item.pid) else {
                return -17;
            };
            let Some(child) = (unsafe { PROCESS_TABLE.get().by_pid(pid) }) else {
                return -17;
            };
            let Some(child_abi) = child.abi_thread_id() else {
                return -17;
            };
            let lifecycle = IDENTITIES.with_ref(|ids| runtime.lifecycle_legacy(ids, child_abi));
            let exit = match lifecycle {
                Ok(Some((State::Terminated, Some(status)))) => Some(status as i64),
                _ => child.exit_status(),
            };
            if let Some(status) = exit {
                if child.state() != ProcessState::Exited {
                    record_process_exit(child_abi, status as i32);
                }
                let stopping = unsafe {
                    SERVICE_SUPERVISOR
                        .get()
                        .stop_requested(item.spec.name, item.pid)
                }
                .unwrap_or(false);
                let acknowledged = unsafe {
                    SERVICE_SUPERVISOR
                        .get()
                        .stop_acknowledged_for(item.spec.name, item.pid)
                }
                .unwrap_or(false);
                let clean_exit = status == 0 && (!stopping || acknowledged);
                let state = match unsafe {
                    SERVICE_SUPERVISOR.get().process_exited(
                        item.spec.name,
                        item.pid,
                        clean_exit,
                        now,
                    )
                } {
                    Ok(state) => state,
                    Err(_) => return -17,
                };
                if !reap_supervised_child(&runtime, parent_pid, pid, child_abi, status) {
                    return -17;
                }
                if !unsafe { SERVICE_REGISTRY.get().clear_pid(item.spec.name, item.pid) } {
                    return -17;
                }
                unsafe {
                    SERVICE_SUPERVISOR.get().reconcile_dependency_failures();
                }
                out!(
                    "NEBULA SUPERVISOR: {} PID {} exited status {} state {:?}\n",
                    core::str::from_utf8(item.spec.name).unwrap_or("service"),
                    item.pid,
                    status,
                    state
                );
            }
        }

        // Health failure is handled through the canonical scheduler kill followed by
        // the same wait/join/reap transaction as an ordinary process exit.
        if let Some((name, pid)) = unsafe { SERVICE_SUPERVISOR.get().health_timeout(now) } {
            let Some(spec) = (unsafe { SERVICE_REGISTRY.get().spec_by_name(name.as_bytes()) })
            else {
                return -17;
            };
            let Some(child_pid) = ProcessId::from_raw(pid) else {
                return -17;
            };
            let Some(child) = (unsafe { PROCESS_TABLE.get().by_pid(child_pid) }) else {
                return -17;
            };
            let Some(child_abi) = child.abi_thread_id() else {
                return -17;
            };
            let Some(handle) = IDENTITIES.with_ref(|ids| ids.resolve(child_abi)) else {
                return -17;
            };
            if dispatch::kill(&SLOT, handle, ABNORMAL_EXIT_STATUS as i32).is_err() {
                return -17;
            }
            record_process_exit(child_abi, ABNORMAL_EXIT_STATUS as i32);
            let state = match unsafe {
                SERVICE_SUPERVISOR
                    .get()
                    .process_exited(spec.name, pid, false, now)
            } {
                Ok(state) => state,
                Err(_) => return -17,
            };
            if !reap_supervised_child(
                &runtime,
                parent_pid,
                child_pid,
                child_abi,
                ABNORMAL_EXIT_STATUS as i64,
            ) || !unsafe { SERVICE_REGISTRY.get().clear_pid(spec.name, pid) }
            {
                return -17;
            }
            unsafe {
                SERVICE_SUPERVISOR.get().reconcile_dependency_failures();
            }
            out!(
                "NEBULA SUPERVISOR: health deadline expired; terminating PID {}\n",
                pid
            );
            out!(
                "NEBULA SUPERVISOR: {} PID {} exited status {} state {:?}\n",
                core::str::from_utf8(spec.name).unwrap_or("service"),
                pid,
                ABNORMAL_EXIT_STATUS,
                state
            );
        }

        // Propagate terminal dependency failure in reverse dependency order. The policy
        // emits one request at a time and suppresses duplicates until exit/reap or timeout.
        if let Some((name, pid, deadline)) =
            unsafe { SERVICE_SUPERVISOR.get().next_dependency_stop(now) }
        {
            out!(
                "NEBULA SUPERVISOR: requesting stop {} PID {} deadline {}\n",
                core::str::from_utf8(name.as_bytes()).unwrap_or("service"),
                pid,
                deadline
            );
        }

        // A non-acknowledging service is force-terminated only after its own deadline.
        // Canonical join/reap and address-space teardown happen before policy completion.
        if let Some((name, pid)) = unsafe { SERVICE_SUPERVISOR.get().shutdown_timeout(now) } {
            let Some(spec) = (unsafe { SERVICE_REGISTRY.get().spec_by_name(name.as_bytes()) })
            else {
                return -17;
            };
            let Some(child_pid) = ProcessId::from_raw(pid) else {
                return -17;
            };
            let Some(child) = (unsafe { PROCESS_TABLE.get().by_pid(child_pid) }) else {
                return -17;
            };
            let Some(child_abi) = child.abi_thread_id() else {
                return -17;
            };
            let Some(handle) = IDENTITIES.with_ref(|ids| ids.resolve(child_abi)) else {
                return -17;
            };
            if dispatch::kill(&SLOT, handle, ABNORMAL_EXIT_STATUS as i32).is_err() {
                return -17;
            }
            record_process_exit(child_abi, ABNORMAL_EXIT_STATUS as i32);
            if !reap_supervised_child(
                &runtime,
                parent_pid,
                child_pid,
                child_abi,
                ABNORMAL_EXIT_STATUS as i64,
            ) || !unsafe { SERVICE_REGISTRY.get().clear_pid(spec.name, pid) }
            {
                return -17;
            }
            if unsafe { SERVICE_SUPERVISOR.get().stop_force_reaped(spec.name, pid) }.is_err() {
                return -17;
            }
            out!(
                "NEBULA SUPERVISOR: force-reaped {} PID {}\n",
                core::str::from_utf8(spec.name).unwrap_or("service"),
                pid
            );
        }

        if unsafe { SERVICE_SUPERVISOR.get().shutdown_complete() } {
            let failed = SERVICE_SPECS.iter().any(|spec| {
                (unsafe { SERVICE_SUPERVISOR.get().state(spec.name) }) == Ok(ServiceState::Failed)
            });
            if failed {
                #[cfg(nebula_multi_service_test)]
                out!("NEBULA SUPERVISOR: dependency shutdown complete\n");
                #[cfg(not(nebula_multi_service_test))]
                out!("NEBULA SUPERVISOR: restart budget exhausted\n");
                return 1;
            }
            #[cfg(nebula_graceful_stop_test)]
            out!("NEBULA SUPERVISOR: graceful shutdown complete\n");
            return 0;
        }

        // The supervisor sleeps through the canonical dispatcher. Timer ticks continue
        // to run services and advance monotonic health, restart and shutdown deadlines.
        if unsafe { runtime.sleep_legacy_translated_ptr(IDENTITIES.as_mut_ptr(), caller, 1) }
            .is_err()
        {
            return -17;
        }
    }
}


/// Bounded serial-console I/O for the first native userland. The caller's SpaceId
/// comes from the canonical identity map; all user buffers pass through NebulaIpcMemory.
fn console_write_syscall(space: SpaceId, frame: &SyscallFrame) -> i64 {
    let length = match usize::try_from(frame.rsi) {
        Ok(length) if length <= CONSOLE_IO_MAX => length,
        _ => return -1,
    };
    if length == 0 {
        return 0;
    }
    let mut bytes = [0u8; CONSOLE_IO_MAX];
    if NebulaIpcMemory::copy_in(space, frame.rdi, &mut bytes[..length]).is_err() {
        return -32;
    }
    for byte in &bytes[..length] {
        putc(*byte);
    }
    length as i64
}

/// Non-blocking COM1 input. Empty input returns -11 so the user process can yield.
fn console_read_syscall(space: SpaceId, frame: &SyscallFrame) -> i64 {
    let capacity = match usize::try_from(frame.rsi) {
        Ok(capacity) if capacity <= CONSOLE_IO_MAX => capacity,
        _ => return -1,
    };
    if capacity == 0 {
        return 0;
    }
    let mut bytes = [0u8; CONSOLE_IO_MAX];
    let mut count = 0usize;
    while count < capacity && inb(COM1 + 5) & 1 != 0 {
        bytes[count] = inb(COM1);
        count += 1;
    }
    if count == 0 {
        return -11;
    }
    if NebulaIpcMemory.copy_out(space, frame.rdi, &bytes[..count]).is_err() {
        return -32;
    }
    count as i64
}

fn process_spawn_syscall(caller: u32, parent_space: SpaceId, frame: &SyscallFrame) -> i64 {
    if frame.rsi == 0
        || frame.rsi > omni8::process::MAX_MODULE_NAME as u64
        || frame.rdx != 0
        || frame.r10 != 0
        || frame.r8 != 0
        || frame.r9 != 0
    {
        return -1;
    }
    let mut name = [0u8; omni8::process::MAX_MODULE_NAME];
    if NebulaIpcMemory::copy_in(parent_space, frame.rdi, &mut name[..frame.rsi as usize]).is_err() {
        return -32;
    }
    process_spawn_named(caller, parent_space, &name[..frame.rsi as usize])
}

/// Spawn one boot-module service through the canonical process table, address-space
/// builder and scheduler. The supervisor supplies only a validated static module name.
fn process_spawn_named(caller: u32, parent_space: SpaceId, module_name: &[u8]) -> i64 {
    if !omni8::process::valid_module_name(module_name) {
        return -1;
    }
    if !reserve_process_resource_slot() {
        return -6;
    }
    let Some(parent) = (unsafe { PROCESS_TABLE.get().by_abi_thread(caller) }) else {
        return -3;
    };
    if parent.address_space() != parent_space || parent.state() == ProcessState::Exited {
        return -17;
    }
    let Some((module_start, module_len)) = boot_module_range(module_name) else {
        return -1;
    };
    // SAFETY: boot_module_range validates the complete module against the reserved Multiboot
    // range and the identity-mapped RAM ceiling.
    let bytes = unsafe { core::slice::from_raw_parts(module_start as *const u8, module_len) };
    let image = match omni8::elf::parse(bytes, USER_WINDOW.start, USER_WINDOW.end) {
        Ok(image) => image,
        Err(_) => return -1,
    };
    let Some(space) = allocate_process_space() else {
        return -6;
    };
    let stack_top = USER_WINDOW.end - PAGE_SIZE;
    let pid = match unsafe {
        PROCESS_TABLE
            .get()
            .reserve_child(parent.pid(), space, image.entry, stack_top)
    } {
        Ok(pid) => pid,
        Err(_) => return -6,
    };
    let abi_id = CHILD_ABI_PREFIX | pid.raw();
    if unsafe { PROCESS_TABLE.get().by_abi_thread(abi_id) }.is_some()
        || IDENTITIES.with_ref(|ids| ids.ensure_id_available(abi_id).is_err())
    {
        unsafe {
            let _ = PROCESS_TABLE.get().cancel_reservation(pid);
        }
        return -6;
    }

    let frames = unsafe { FRAMES.get() };
    let mut mem = Identity;
    let mut mapper = match NebulaAddressSpace::create(&mut mem, frames, USER_WINDOW) {
        Ok(mapper) => mapper,
        Err(_) => {
            unsafe {
                let _ = PROCESS_TABLE.get().cancel_reservation(pid);
            }
            return -6;
        }
    };
    let ram_top = BOOT_RAM_TOP.load(Ordering::Acquire);
    if build_kernel_map(&mut mapper, ram_top).is_err() {
        if mapper.destroy_tables_checked(&current_active_root_snapshot()).is_err() {
            fail("Nebula child kernel-map rollback");
        }
        unsafe {
            let _ = PROCESS_TABLE.get().cancel_reservation(pid);
        }
        return -6;
    }
    let mut sink = NebulaProcessSink::new(mapper, space);
    let loaded = match omni8::process::load_process(
        bytes,
        USER_WINDOW,
        stack_top,
        CHILD_STACK_PAGES,
        &mut sink,
    ) {
        Ok(image) => image,
        Err(_) => {
            sink.abort();
            unsafe {
                let _ = PROCESS_TABLE.get().cancel_reservation(pid);
            }
            return -6;
        }
    };
    if loaded.entry != image.entry || sink.pages == 0 {
        sink.abort();
        unsafe {
            let _ = PROCESS_TABLE.get().cancel_reservation(pid);
        }
        return -17;
    }

    let params = ThreadParams {
        entry: user_mode_entry as *const () as usize as u64,
        arg: abi_id as u64,
        priority: Priority::new(4).unwrap_or_else(|_| fail("Nebula child priority")),
    };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    let created = IDENTITIES.with_mut(|ids| runtime.create_legacy(ids, abi_id, params, space));
    if created.is_err() {
        sink.abort();
        unsafe {
            let _ = PROCESS_TABLE.get().cancel_reservation(pid);
        }
        return -6;
    }
    // With IF masked by the SYSCALL entry, the new thread cannot run before its
    // process-table binding is published. The scheduler already bound its ABI identity.
    unsafe {
        PROCESS_TABLE
            .get()
            .bind_abi_thread(pid, abi_id)
            .unwrap_or_else(|_| fail("Nebula child process identity publication"));
    }
    let root = sink
        .root()
        .unwrap_or_else(|| fail("Nebula child root missing"));
    if !remember_process_resources(ProcessResources {
        pid,
        abi_id,
        space,
        root,
    }) {
        fail("Nebula child resource registry publication");
    }
    out!("NEBULA CHILD PUBLISHED: pid={} abi={} space={} root={:#x} entry={:#x} stack={:#x}\\n", pid.raw(), abi_id, space, resources.root, loaded.entry, loaded.stack_pointer);
    drop(sink);
    pid.raw() as i64
}

fn process_wait_syscall(caller: u32, frame: &SyscallFrame) -> i64 {
    if frame.rdi == 0
        || frame.rdi > u32::MAX as u64
        || frame.rsi == 0
        || frame.rdx != 0
        || frame.r10 != 0
        || frame.r8 != 0
        || frame.r9 != 0
    {
        return -1;
    }
    let Some(parent) = (unsafe { PROCESS_TABLE.get().by_abi_thread(caller) }) else {
        return -3;
    };
    let Some(child_pid) = ProcessId::from_raw(frame.rdi as u32) else {
        return -1;
    };
    let Some(child) = (unsafe { PROCESS_TABLE.get().by_pid(child_pid) }) else {
        return -1;
    };
    if child.parent() != Some(parent.pid()) {
        return -3;
    }
    let Some(child_abi) = child.abi_thread_id() else {
        return -17;
    };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    // SAFETY: the static identity map remains valid and is serialized while this syscall
    // blocks; join_legacy_ptr releases all map borrows before switching and revalidates caller.
    let joined = unsafe { runtime.join_legacy_ptr(IDENTITIES.as_mut_ptr(), caller, child_abi) };
    if !matches!(joined, Ok(Some(_))) {
        return -17;
    }

    let state = IDENTITIES.with_ref(|ids| runtime.lifecycle_legacy(ids, child_abi));
    let status = match state {
        Ok(Some((State::Terminated, Some(status)))) => status,
        _ => return -17,
    };
    let current_child = unsafe { PROCESS_TABLE.get().by_pid(child_pid) };
    if current_child.is_some_and(|record| record.state() != ProcessState::Exited) {
        unsafe {
            PROCESS_TABLE
                .get()
                .mark_exited_by_pid(child_pid, status as i64)
                .unwrap_or_else(|_| fail("Nebula abnormal child-exit reconciliation"));
            let init = ProcessId::from_raw(1).unwrap_or_else(|| fail("Nebula init PID"));
            PROCESS_TABLE
                .get()
                .reparent_children(child_pid, init)
                .unwrap_or_else(|_| fail("Nebula abnormal-exit orphan reparenting"));
        }
    }
    let status = match unsafe { PROCESS_TABLE.get().peek_wait(parent.pid(), child_pid) } {
        Ok(status) => status,
        Err(_) => return -17,
    };
    if NebulaIpcMemory
        .copy_out(parent.address_space(), frame.rsi, &status.to_le_bytes())
        .is_err()
    {
        return -32;
    }
    if unsafe { PROCESS_TABLE.get().commit_wait(parent.pid(), child_pid) }.is_err() {
        return -17;
    }

    let Some(resources) = (unsafe {
        PROCESS_RESOURCES
            .get()
            .iter()
            .flatten()
            .find(|resource| resource.pid == child_pid)
            .copied()
    }) else {
        fail("Nebula child resource record missing");
    };
    let ipc_scheduler = unsafe { CanonicalIpcScheduler::new(&runtime, IDENTITIES.as_mut_ptr()) };
    IPC.cleanup_space_with_scheduler(resources.space, &ipc_scheduler);
    let reaped_status =
        IDENTITIES.with_mut(|ids| runtime.reap_terminated_legacy_id(ids, resources.abi_id));
    if reaped_status != Some(status as i32) {
        fail("Nebula child canonical thread reaping");
    }
    if !unregister_address_space(resources.space, resources.root)
        || address_space_root(resources.space).is_some()
    {
        fail("Nebula child address-space unregister");
    }
    let frames = unsafe { FRAMES.get() };
    let mut mem = Identity;
    let mapper = NebulaAddressSpace::from_root(&mut mem, frames, resources.root, USER_WINDOW)
        .unwrap_or_else(|_| fail("Nebula child teardown mapper"));
    if mapper.destroy_owned_user_space_checked(&current_active_root_snapshot()).is_err() {
        fail("Nebula child frame reclamation");
    }
    unsafe {
        PROCESS_TABLE
            .get()
            .mark_resources_reclaimed(child_pid)
            .unwrap_or_else(|_| fail("Nebula child resource lifecycle"));
        PROCESS_TABLE
            .get()
            .reap(child_pid)
            .unwrap_or_else(|_| fail("Nebula child process record reap"));
    }
    let removed = take_process_resources(child_pid);
    if removed.is_none() {
        fail("Nebula child resource registry removal");
    }
    0
}

pub fn timer_tick() {
    if ACTIVE.load(Ordering::Acquire) {
        let _ = dispatch::tick(&SLOT);
    }
}

/// Complete the canonical scheduler preemption point after the timer PIC has been
/// acknowledged. The interrupt frame remains on the interrupted thread's own stack.
pub fn timer_preempt_point() {
    if ACTIVE.load(Ordering::Acquire) {
        // SAFETY: called by the timer trap after EOI; the IRQ-safe boundary masks IF
        // and preserves the interrupted thread's stack until it is scheduled again.
        let _ = unsafe { dispatch::preempt_point_irqsafe(&SLOT) };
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
        cr0 |= 1 << 1; // MP=1
        asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
        cr4 |= (1 << 9) | (1 << 10); // OSFXSR | OSXMMEXCPT
        asm!("mov cr4, {}", in(reg) cr4, options(nomem, nostack));
        asm!("fninit", options(nomem, nostack));
    }

    if !dispatch::install_hooks(&CPU_HOOKS) {
        fail("Nebula CPU hooks already installed");
    }
    switch::install_hooks(first_run, thread_exit);

    let arena = unsafe { ARENA.get() };
    let base = arena.0.as_ptr() as u64;
    let len = ARENA_BYTES as u64;
    let mem =
        IdentityStackMemory::new(base, len).unwrap_or_else(|| fail("Nebula stack arena range"));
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
    unsafe {
        msr::init_syscall(PERCPU.get() as *mut PerCpu);
    }
    let (init_entry, init_stack) = build_user_space(ram_top);
    let process_pid = unsafe {
        PROCESS_TABLE
            .get()
            .reserve_init(7, init_entry, init_stack)
            .unwrap_or_else(|_| fail("Nebula initial process reservation"))
    };
    if process_pid != ProcessId::from_raw(1).unwrap_or_else(|| fail("Nebula initial PID")) {
        fail("Nebula initial process PID identity");
    }

    let idle_handle = SLOT
        .with(|kernel| kernel.create_idle(idle as *const () as usize as u64, 0))
        .unwrap_or_else(|_| fail("Nebula idle thread creation"));
    let _ = idle_handle;
    for id in 1..=2u32 {
        let params = ThreadParams {
            entry: worker as *const () as usize as u64,
            arg: id as u64,
            priority: Priority::new(4).unwrap_or_else(|_| fail("Nebula worker priority")),
        };
        // SAFETY: the identity map is static and only mutated here before any thread runs.
        let runtime = unsafe { SyscallRuntime::new(&SLOT) };
        IDENTITIES
            .with_mut(|identities| runtime.create_legacy(identities, id, params, 0))
            .unwrap_or_else(|_| fail("Nebula canonical worker registration"));
    }
    let user_params = ThreadParams {
        entry: user_mode_entry as *const () as usize as u64,
        arg: USER_PROCESS_ABI_ID as u64,
        priority: Priority::new(4).unwrap_or_else(|_| fail("Nebula user-thread priority")),
    };
    let runtime = unsafe { SyscallRuntime::new(&SLOT) };
    IDENTITIES
        .with_mut(|identities| {
            runtime.create_legacy(identities, USER_PROCESS_ABI_ID, user_params, 7)
        })
        .unwrap_or_else(|_| fail("Nebula canonical ring-3 process thread registration"));
    unsafe {
        PROCESS_TABLE
            .get()
            .bind_abi_thread(process_pid, USER_PROCESS_ABI_ID)
            .unwrap_or_else(|_| fail("Nebula initial process identity binding"));
    }

    // Publish the immutable syscall view only after all legacy identities are bound.
    let binding = BINDING.initialize();
    binding.install_exit_hook(record_process_exit);
    install_nebula_syscall_binding(binding);
    install_syscall_hook(Some(nebula_ipc_syscall_dispatch));
    ACTIVE.store(true, Ordering::Release);

    let pic =
        timer::pic_sequence(0x20, 0x28, 0xFE, 0xFF).unwrap_or_else(|_| fail("Nebula PIC sequence"));
    let pit = timer::pit_sequence(100).unwrap_or_else(|_| fail("Nebula PIT sequence"));
    for (port, value) in pic.iter().chain(pit.iter()) {
        outb(*port, *value);
    }

    out!("NEBULA RUNTIME: canonical scheduler and syscall binding installed\n");
    // SAFETY: all hooks, stacks, per-CPU state and thread identities are published.
    unsafe { asm!("sti", options(nomem, nostack)) };
    // SAFETY: bootstrap context is not holding a lock and the canonical slot is pinned.
    if unsafe { dispatch::reschedule_irqsafe(&SLOT) }.is_err() {
        fail("Nebula initial dispatch");
    }
    fail("Nebula bootstrap unexpectedly resumed");
}
