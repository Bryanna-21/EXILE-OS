//! OMNI Batch 8 bare-metal kernel (x86-64, Multiboot v1, single CPU).
//!
//! Built as a `staticlib` and linked with `arch/x86_64/*.S` by `scripts/build.sh`.
//! Nothing here has been executed on a CPU or in QEMU in the authoring environment;
//! see REPORT.md. Build-time `--cfg` switches:
//!   test_exit        exit QEMU through isa-debug-exit (0x10 -> status 33, 0x11 -> status 35)
//!   omni8_ring3      also run the ring-3 / SYSCALL stage
//!   omni8_preempt    also run the tick-driven preemption stage (real PIT ticks, two kernel threads)
//!   omni8_user_fault (with omni8_ring3) run the ring-3 program that must fault
//!   omni8_fault_trap deliberately take an unexpected #UD to exercise the fatal path
#![no_std]
#![allow(unexpected_cfgs)]
#![deny(unsafe_op_in_unsafe_fn)]
// Build variants compile different stages out, which leaves their inputs unused.
#![allow(dead_code)]


#[cfg(nebula_runtime)]
extern crate nebula_scheduler_core;

use core::arch::asm;
use core::cell::UnsafeCell;
use core::fmt::{self, Write};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[cfg(not(nebula_runtime))]
use omni_kernel7::sched::Sched;
#[cfg(not(nebula_runtime))]
use omni_kernel7::syscall::Kernel;
#[cfg(any(omni8_ring3, omni8_native_init))]
use omni_kernel7::syscall::{SyscallFrame, install_syscall_hook};
#[cfg(not(nebula_runtime))]
use omni_kernel7::uaccess::UserBacking;
use omni8::desc::{
    GDT_LIMIT, Gdt, IST_DOUBLE_FAULT, IST_FATAL, IST_IRQ, IST_MACHINE_CHECK, IST_NMI,
    SEL_KERNEL_CODE, SEL_TSS, Tss,
};
use omni8::nebula_address_space::OmniAddressSpaceBackend;
use omni8::nebula_interrupt_contract::InterruptController as NebulaInterruptController;
#[cfg(omni8_native_init)]
use omni8::elf::PageSink;
use omni8::frames::{CEILING, FRAME_SIZE, FrameAllocator};
use omni8::idt::{
    IDT_LIMIT, Idt, IdtEntry, TIMER_VECTOR, TrapFrame, VECTOR_USER_TEST, ist_for_vector,
};
use omni8::multiboot::{self, INFO_BYTES, Region};
use omni8::paging::{
    FrameSource, HUGE_SIZE, MapError, Mapper, PAGE_SIZE, Perms, PhysMem, UserWindow, translate,
};
use omni8::preempt::Preempt;
#[cfg(omni8_native_init)]
use omni8::process::{self, ProcessScheduler, ProcessSink};
use omni8::selftest::{self, Expectation, Observation, OrderLog};
use omni8::timer::{self, Ticks};
#[cfg(any(omni8_ring3, omni8_native_init))]
use omni10::abi::AbiMode;
#[cfg(any(omni8_ring3, omni8_native_init))]
use omni11::sys::IpcKernel;

// ---- global state -----------------------------------------------------------------------

/// Interior-mutable global. The kernel is single-CPU and the only asynchronous code (the
/// trap dispatcher) touches atomics only, so unsynchronised access from the main flow is sound.
struct Global<T>(UnsafeCell<T>);
// SAFETY: see above; single CPU, no concurrent mutable access.
unsafe impl<T> Sync for Global<T> {}
impl<T> Global<T> {
    const fn new(v: T) -> Self {
        Global(UnsafeCell::new(v))
    }
    #[allow(clippy::mut_from_ref)]
    unsafe fn get(&self) -> &mut T {
        // SAFETY: caller guarantees exclusive use.
        unsafe { &mut *self.0.get() }
    }
}

const STACK_BYTES: usize = 16 * 1024;
#[repr(C, align(16))]
struct Stack([u8; STACK_BYTES]);
impl Stack {
    const fn new() -> Self {
        Stack([0; STACK_BYTES])
    }
    fn top(&self) -> u64 {
        self.0.as_ptr() as u64 + STACK_BYTES as u64
    }
}

static GDT: Global<Option<Gdt>> = Global::new(None);
/// Keep the packed architectural TSS layout while guaranteeing the descriptor base is 8-aligned.
#[repr(C, align(8))]
struct AlignedTss(Tss);
static TSS: Global<Option<AlignedTss>> = Global::new(None);
static IDT: Global<Idt> = Global::new(Idt::new());
static FRAMES: Global<FrameAllocator> = Global::new(FrameAllocator::new());
// UnsafeCell-backed globals force writable .data/.bss placement; immutable statics land in
// .rodata, which the CPU cannot write when it pushes an interrupt frame onto an IST stack.
static RSP0_STACK: Global<Stack> = Global::new(Stack::new());
static IST_STACKS: Global<[Stack; 5]> = Global::new([
    Stack::new(),
    Stack::new(),
    Stack::new(),
    Stack::new(),
    Stack::new(),
]);
static TICKS: Ticks = Ticks::new();
/// Time-slice accounting for deferred preemption: only the timer interrupt writes it, atomics only.
static PREEMPT: Preempt = match Preempt::new(2) {
    Ok(p) => p,
    Err(_) => panic!("invalid preemption quantum"),
};
static ORDER_LOG: OrderLog = OrderLog::new();
/// Fixed-capacity address-space root registry for the early single-CPU boot path.
/// Space 0 is the kernel root; user spaces occupy IDs 1..MAX_ADDRESS_SPACES-1.
/// A zero root means the slot is not registered. Roots are published only after the
/// page tables have been completely built and validated.
const MAX_ADDRESS_SPACES: usize = 16;
static ADDRESS_SPACE_ROOTS: [AtomicU64; MAX_ADDRESS_SPACES] =
    [const { AtomicU64::new(0) }; MAX_ADDRESS_SPACES];

fn register_address_space(space: u16, root: u64) -> bool {
    let Some(slot) = ADDRESS_SPACE_ROOTS.get(space as usize) else {
        return false;
    };
    if space == 0 || root == 0 || root >= CEILING || root & (PAGE_SIZE - 1) != 0 {
        return false;
    }
    slot.compare_exchange(0, root, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

fn address_space_root(space: u16) -> Option<u64> {
    if space == 0 {
        let root = KERNEL_ROOT.load(Ordering::Acquire);
        return (root != 0).then_some(root);
    }
    ADDRESS_SPACE_ROOTS
        .get(space as usize)
        .map(|slot| slot.load(Ordering::Acquire))
        .filter(|root| *root != 0)
}

fn unregister_address_space(space: u16, expected_root: u64) -> bool {
    if space == 0 || expected_root == 0 {
        return false;
    }
    ADDRESS_SPACE_ROOTS.get(space as usize).is_some_and(|slot| {
        slot.compare_exchange(expected_root, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    })
}

/// Physical-memory user copy backend. It resolves every SpaceId through registered roots
/// and never dereferences a user virtual address from ring 0. Page tables remain immutable
/// during this single-CPU boot test.
#[cfg(not(nebula_runtime))]
struct MappedUserBacking;

#[cfg(not(nebula_runtime))]
impl MappedUserBacking {
    fn validated_root(space: u16, addr: u64, len: usize, write: bool) -> Option<u64> {
        let root = address_space_root(space)?;
        let end = addr.checked_add(len as u64)?;
        let mut cur = addr;
        while cur < end {
            let t = translate(&Identity, root, cur)?;
            if !t.user || (write && !t.write) || t.phys >= CEILING {
                return None;
            }
            let n = core::cmp::min(PAGE_SIZE - (cur & (PAGE_SIZE - 1)), end - cur);
            if t.phys.checked_add(n).is_none_or(|p| p > CEILING) {
                return None;
            }
            cur += n;
        }
        Some(root)
    }
}

#[cfg(not(nebula_runtime))]
impl UserBacking for MappedUserBacking {
    fn read(&self, space: u16, addr: u64, out: &mut [u8]) -> bool {
        let Some(root) = Self::validated_root(space, addr, out.len(), false) else {
            return false;
        };
        let mut copied = 0usize;
        while copied < out.len() {
            let va = match addr.checked_add(copied as u64) {
                Some(v) => v,
                None => return false,
            };
            let Some(t) = translate(&Identity, root, va) else {
                return false;
            };
            let n = core::cmp::min(
                (PAGE_SIZE - (va & (PAGE_SIZE - 1))) as usize,
                out.len() - copied,
            );
            // SAFETY: the complete range was prevalidated page-by-page as present and USER;
            // the resulting physical addresses are in the kernel's identity-mapped RAM window.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    t.phys as *const u8,
                    out.as_mut_ptr().add(copied),
                    n,
                );
            }
            copied += n;
        }
        true
    }

    fn write(&self, space: u16, addr: u64, data: &[u8]) -> bool {
        let Some(root) = Self::validated_root(space, addr, data.len(), true) else {
            return false;
        };
        let mut copied = 0usize;
        while copied < data.len() {
            let va = match addr.checked_add(copied as u64) {
                Some(v) => v,
                None => return false,
            };
            let Some(t) = translate(&Identity, root, va) else {
                return false;
            };
            let n = core::cmp::min(
                (PAGE_SIZE - (va & (PAGE_SIZE - 1))) as usize,
                data.len() - copied,
            );
            // SAFETY: the complete range was prevalidated page-by-page as present, USER and
            // writable; the physical range is in the kernel's identity-mapped RAM window.
            unsafe {
                core::ptr::copy_nonoverlapping(data.as_ptr().add(copied), t.phys as *mut u8, n);
            }
            copied += n;
        }
        true
    }
}

#[cfg(not(nebula_runtime))]
static USER_BACKING: MappedUserBacking = MappedUserBacking;
#[cfg(not(nebula_runtime))]
static KERNEL: Kernel = Kernel::new(&USER_BACKING, false);
#[cfg(any(omni8_ring3, omni8_native_init))]
static IPC: IpcKernel<'static> = IpcKernel::new(&KERNEL, &USER_BACKING);

#[cfg(any(omni8_ring3, omni8_native_init))]
unsafe extern "C" fn omni8_ipc_syscall_dispatch(frame: *mut SyscallFrame) {
    if frame.is_null() {
        return;
    }
    // SAFETY: the SYSCALL entry stub passes its exclusively owned saved frame.
    #[cfg(omni8_native_init)]
    let tracked = native_init_stage::before_syscall(unsafe { &*frame });
    #[cfg(omni8_native_init)]
    if matches!(
        unsafe { (*frame).rax },
        native_init_stage::SYS_PROCESS_EXEC
            | native_init_stage::SYS_PROCESS_SPAWN
            | native_init_stage::SYS_PROCESS_WAIT
            | native_init_stage::SYS_SERVICE_MANAGER_REAP
            | native_init_stage::SYS_SERVICE_MANAGER_START
            | native_init_stage::SYS_SERVICE_SUPERVISE
            | native_init_stage::SYS_SERVICE_HEARTBEAT
            | native_init_stage::SYS_ROOTFS_READ
            | native_init_stage::SYS_ROOTFS_LIST
            | native_init_stage::SYS_ROOTFS_WRITE
    ) {
        native_init_stage::process_syscall(unsafe { &mut *frame });
    } else {
        IPC.syscall(AbiMode::Omni, unsafe { &mut *frame });
    }
    #[cfg(not(omni8_native_init))]
    IPC.syscall(AbiMode::Omni, unsafe { &mut *frame });
    #[cfg(omni8_native_init)]
    if let Some((number, thread)) = tracked {
        native_init_stage::after_syscall(number, thread);
    }
}

// ---- assembly interface ------------------------------------------------------------------

unsafe extern "C" {
    static omni8_isr_table: [u64; 48];
    fn omni8_isr_user_test();
    fn omni8_probe_read(addr: u64);
    fn omni8_probe_write(addr: u64, value: u64);
    fn omni8_probe_exec(addr: u64);
    fn omni8_probe_ud();
    fn omni8_probe_bp();
    fn omni8_probe_de();
    fn omni8_probe_nop();
    fn omni8_enter_user(frame: *const u64) -> !;
    static omni8_probe_sp: u64;
    static omni8_probe_resume: u64;
    static omni8_user_blob_start: u8;
    static omni8_user_blob_end: u8;
    static omni8_user_fault_blob_start: u8;
    static omni8_user_fault_blob_end: u8;
    static omni8_nebula_user_blob_start: u8;
    static omni8_nebula_user_blob_end: u8;
    static omni8_boot_stack_top: u8;
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __image_end: u8;
}

macro_rules! sym {
    ($s:ident) => {
        // Taking the address of an extern static is safe; the value is never read.
        (&raw const $s) as u64
    };
}

// ---- port I/O and serial -----------------------------------------------------------------

const COM1: u16 = 0x3F8;
const DEBUG_EXIT: u16 = 0xF4;

fn outb(port: u16, v: u8) {
    // SAFETY: port I/O in ring 0.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack, preserves_flags))
    }
}
fn outl(port: u16, v: u32) {
    // SAFETY: port I/O in ring 0.
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") v, options(nomem, nostack, preserves_flags))
    }
}
fn inb(port: u16) -> u8 {
    let v: u8;
    // SAFETY: port I/O in ring 0.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") v, options(nomem, nostack, preserves_flags))
    }
    v
}

fn putc(b: u8) {
    for _ in 0..100_000 {
        if inb(COM1 + 5) & 0x20 != 0 {
            outb(COM1, b);
            return;
        }
    }
    // transmitter never became ready: drop the byte rather than hang
}

struct Serial;
impl Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            putc(b);
        }
        Ok(())
    }
}

macro_rules! out {
    ($($a:tt)*) => {{ let _ = write!(Serial, $($a)*); }};
}

#[cfg(any(ata_pio_test, omni8_rootfs))]
mod ata_pio;

#[cfg(nebula_runtime)]
mod nebula_runtime;

#[cfg(omni8_native_init)]
mod root_vfs;

#[cfg(omni8_native_init)]
mod service_manifest;

fn finish(ok: bool) -> ! {
    if ok {
        out!("OMNI8 TEST PASS\n");
    }
    #[cfg(test_exit)]
    outl(DEBUG_EXIT, if ok { 0x10 } else { 0x11 });
    #[cfg(not(test_exit))]
    let _ = (outl as fn(u16, u32), DEBUG_EXIT);
    loop {
        // SAFETY: stop this CPU for good.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) }
    }
}

fn fail(msg: &str) -> ! {
    out!("OMNI8 FAIL: {}\n", msg);
    finish(false)
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    out!("OMNI8 FAIL: Rust panic\n");
    out!("OMNI8   {}\n", info);
    finish(false)
}

/// The unoptimised build of `core` references the unwinding personality routine even though
/// panics abort. Nothing ever unwinds, so a call here is a bug: stop.
#[unsafe(no_mangle)]
pub extern "C" fn rust_eh_personality() -> ! {
    fail("unwinding is not supported")
}

// ---- compiler runtime helpers (no libc is linked) ----------------------------------------

/// # Safety
/// Standard `memcpy` contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    // SAFETY: caller contract; rep movsb copies forward.
    unsafe {
        asm!("rep movsb", inout("rcx") n => _, inout("rdi") dst => _, inout("rsi") src => _, options(nostack, preserves_flags))
    };
    dst
}

/// # Safety
/// Standard `memmove` contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dst as usize) <= (src as usize) || (dst as usize) >= (src as usize).wrapping_add(n) {
        // SAFETY: forward copy is safe when the destination does not overlap the tail.
        return unsafe { memcpy(dst, src, n) };
    }
    // SAFETY: overlapping with dst above src: copy backwards.
    unsafe {
        asm!("std", "rep movsb", "cld",
            inout("rcx") n => _,
            inout("rdi") (dst as usize).wrapping_add(n).wrapping_sub(1) => _,
            inout("rsi") (src as usize).wrapping_add(n).wrapping_sub(1) => _,
            options(nostack));
    }
    dst
}

/// # Safety
/// Standard `memset` contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8 {
    // SAFETY: caller contract.
    unsafe {
        asm!("rep stosb", inout("rcx") n => _, inout("rdi") dst => _, in("al") c as u8, options(nostack, preserves_flags))
    };
    dst
}

/// # Safety
/// Standard `memcmp` contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        // SAFETY: caller contract.
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

/// # Safety
/// Standard `bcmp` contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    // SAFETY: caller contract.
    unsafe { memcmp(a, b, n) }
}

// ---- control registers -------------------------------------------------------------------

fn read_cr2() -> u64 {
    let v: u64;
    // SAFETY: reading CR2 has no side effects.
    unsafe { asm!("mov {}, cr2", out(reg) v, options(nomem, nostack, preserves_flags)) }
    v
}
fn read_cr3() -> u64 {
    let v: u64;
    // SAFETY: reading CR3 has no side effects.
    unsafe { asm!("mov {}, cr3", out(reg) v, options(nomem, nostack, preserves_flags)) }
    v
}
fn write_cr3(v: u64) {
    // SAFETY: caller passes a root whose mappings cover the running code and stack.
    unsafe { asm!("mov cr3, {}", in(reg) v, options(nostack, preserves_flags)) }
}

// ---- trap dispatch -----------------------------------------------------------------------

const NO_VECTOR: u64 = u64::MAX;
static EXPECT_VECTOR: AtomicU64 = AtomicU64::new(NO_VECTOR);
static OBS_VALID: AtomicBool = AtomicBool::new(false);
static OBS_VECTOR: AtomicU64 = AtomicU64::new(0);
static OBS_ERROR: AtomicU64 = AtomicU64::new(0);
static OBS_CR2: AtomicU64 = AtomicU64::new(0);
static OBS_USER: AtomicBool = AtomicBool::new(false);
static USER_INT_SEEN: AtomicBool = AtomicBool::new(false);
static SPURIOUS: AtomicU64 = AtomicU64::new(0);

/// Called by `isr_common` with the saved register frame. Returning resumes the interrupted
/// context (possibly with a rewritten frame).
///
struct OmniPicController;

impl omni8::nebula_interrupt_contract::InterruptController for OmniPicController {
    fn kind(&self) -> omni8::nebula_interrupt_contract::ControllerKind {
        omni8::nebula_interrupt_contract::ControllerKind::Pic8259
    }

    fn capabilities(&self) -> omni8::nebula_interrupt_contract::ControllerCapabilities {
        omni8::nebula_interrupt_contract::ControllerCapabilities::ACKNOWLEDGE
    }

    fn acknowledge(
        &mut self,
        vector: u8,
    ) -> Result<(), omni8::nebula_interrupt_contract::ControllerError> {
        let irq = vector
            .checked_sub(0x20)
            .ok_or(omni8::nebula_interrupt_contract::ControllerError::InvalidVector)?;
        let plan = omni8::nebula_interrupt_contract::pic_eoi_plan(irq)
            .map_err(|_| omni8::nebula_interrupt_contract::ControllerError::InvalidIrq)?;
        if plan.slave {
            outb(timer::PIC2_CMD, timer::PIC_EOI);
        }
        if plan.master {
            outb(timer::PIC1_CMD, timer::PIC_EOI);
        }
        Ok(())
    }
}

fn pic_eoi(vector: u8) {
    let mut controller = OmniPicController;
    let _ = NebulaInterruptController::acknowledge(&mut controller, vector);
}

/// # Safety
/// `f` must point at the frame `isr_common` just built.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omni8_trap_dispatch(f: *mut TrapFrame) {
    // SAFETY: contract above.
    let f = unsafe { &mut *f };
    let v = f.vector;
    if v == TIMER_VECTOR as u64 {
        TICKS.tick();
        // IPC receive deadlines use scheduler ticks. The scheduler lock masks interrupts, so
        // this interrupt-side tick cannot recurse while a scheduler critical section is held.
        #[cfg(omni8_ring3)]
        KERNEL.sched.tick();
        #[cfg(nebula_runtime)]
        nebula_runtime::timer_tick();
        // Lock-free time-slice accounting only: the interrupted thread may hold the scheduler lock.
        PREEMPT.on_tick();
        pic_eoi(TIMER_VECTOR);
        #[cfg(nebula_runtime)]
        nebula_runtime::timer_preempt_point();
        return;
    }
    if (0x21..=0x2F).contains(&v) {
        // Only IRQ0 is unmasked, so anything else is spurious. Acknowledge and count it.
        SPURIOUS.fetch_add(1, Ordering::Relaxed);
        pic_eoi(v as u8);
        return;
    }
    if v == VECTOR_USER_TEST as u64 && f.from_user() {
        USER_INT_SEEN.store(true, Ordering::SeqCst);
        return;
    }
    if v == EXPECT_VECTOR.load(Ordering::SeqCst) && !f.from_user() {
        OBS_VECTOR.store(v, Ordering::SeqCst);
        OBS_ERROR.store(f.error_code, Ordering::SeqCst);
        OBS_CR2.store(read_cr2(), Ordering::SeqCst);
        OBS_USER.store(false, Ordering::SeqCst);
        OBS_VALID.store(true, Ordering::SeqCst);
        EXPECT_VECTOR.store(NO_VECTOR, Ordering::SeqCst);
        // SAFETY: both statics are written by the probe routine before it executes the
        // instruction that traps.
        unsafe {
            f.rip = core::ptr::read_volatile(core::ptr::addr_of!(omni8_probe_resume));
            f.rsp = core::ptr::read_volatile(core::ptr::addr_of!(omni8_probe_sp));
        }
        return;
    }
    let _ = write_fatal(f);
    finish(false);
}

fn write_fatal(f: &TrapFrame) -> fmt::Result {
    omni8::report::write_trap_report(&mut Serial, f, read_cr2(), read_cr3())?;
    writeln!(Serial, "OMNI8 FAIL: unexpected exception")
}

// ---- descriptor tables -------------------------------------------------------------------

#[repr(C, packed)]
struct DescPtr {
    limit: u16,
    base: u64,
}

fn install_gdt_tss() {
    // SAFETY: single CPU, interrupts disabled, before any trap can use these stacks.
    let (ist_tops, rsp0_top) = unsafe {
        let stacks = IST_STACKS.get();
        let rsp0 = RSP0_STACK.get();
        (
            [
                stacks[0].top(),
                stacks[1].top(),
                stacks[2].top(),
                stacks[3].top(),
                stacks[4].top(),
                0,
                0,
            ],
            rsp0.top(),
        )
    };
    // IST numbering: 1 fatal, 2 #DF, 3 NMI, 4 #MC, 5 IRQ (see omni8::desc).
    debug_assert!(
        IST_FATAL == 1
            && IST_DOUBLE_FAULT == 2
            && IST_NMI == 3
            && IST_MACHINE_CHECK == 4
            && IST_IRQ == 5
    );
    let tss = match Tss::new(rsp0_top, ist_tops) {
        Ok(t) => t,
        Err(_) => fail("tss construction"),
    };
    // SAFETY: single CPU, before any interrupt can use these tables.
    let (tss_ref, gdt_ref) = unsafe { (TSS.get(), GDT.get()) };
    *tss_ref = Some(AlignedTss(tss));
    let tss_base = tss_ref
        .as_ref()
        .map(|t| &t.0 as *const Tss as u64)
        .unwrap_or(0);
    let gdt = match Gdt::new(tss_base) {
        Ok(g) => g,
        Err(_) => fail("gdt construction"),
    };
    if gdt.validate(tss_base).is_err() {
        fail("gdt validation");
    }
    *gdt_ref = Some(gdt);
    let base = gdt_ref
        .as_ref()
        .map(|g| g.entries.as_ptr() as u64)
        .unwrap_or(0);
    let ptr = DescPtr {
        limit: GDT_LIMIT,
        base,
    };
    // SAFETY: the GDT is 'static and valid; selectors reloaded match its layout; the TSS
    // descriptor at SEL_TSS is present and not busy.
    unsafe {
        asm!("lgdt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags));
        asm!(
            "pushq $0x08",
            "leaq 2f(%rip), %rax",
            "pushq %rax",
            "lretq",
            "2:",
            "movw $0x10, %ax",
            "movw %ax, %ds",
            "movw %ax, %es",
            "movw %ax, %ss",
            "xorl %eax, %eax",
            "movw %ax, %fs",
            "movw %ax, %gs",
            out("rax") _,
            options(att_syntax)
        );
        asm!("ltr ax", in("ax") SEL_TSS, options(nomem, nostack, preserves_flags));
    }
    out!("OMNI8 GDT: loaded\n");
    out!("OMNI8 TSS: loaded\n");
}

fn install_idt() {
    // SAFETY: single CPU, before interrupts are enabled.
    let idt = unsafe { IDT.get() };
    for v in 0..48usize {
        // SAFETY: the table is defined by isr.S with exactly 48 entries.
        let h = unsafe { omni8_isr_table[v] };
        let e = match IdtEntry::interrupt_gate(h, SEL_KERNEL_CODE, ist_for_vector(v), 0) {
            Ok(e) => e,
            Err(_) => fail("idt gate"),
        };
        if idt.set(v, e).is_err() {
            fail("idt set");
        }
    }
    let user_gate = match IdtEntry::interrupt_gate(
        omni8_isr_user_test as *const () as usize as u64,
        SEL_KERNEL_CODE,
        IST_IRQ,
        3,
    ) {
        Ok(e) => e,
        Err(_) => fail("idt user gate"),
    };
    if idt.set(VECTOR_USER_TEST as usize, user_gate).is_err()
        || idt
            .validate(&[TIMER_VECTOR as usize, VECTOR_USER_TEST as usize])
            .is_err()
    {
        fail("idt validation");
    }
    let ptr = DescPtr {
        limit: IDT_LIMIT,
        base: idt.entries.as_ptr() as u64,
    };
    // SAFETY: the IDT is 'static and every gate was validated.
    unsafe { asm!("lidt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags)) };
    out!("OMNI8 IDT: loaded\n");
}

// ---- memory ------------------------------------------------------------------------------

struct Identity;
impl omni8::nebula_memory_contract::PhysicalMemory for Identity {
    fn read_u64(
        &self,
        address: omni8::nebula_memory_contract::PhysAddr,
    ) -> Result<u64, omni8::nebula_memory_contract::MemoryError> {
        let phys = address.get();
        if phys % 8 != 0 {
            return Err(omni8::nebula_memory_contract::MemoryError::Misaligned);
        }
        check_identity_window(phys, 8)?;
        // SAFETY: the checked physical window is identity mapped by the boot page tables.
        Ok(unsafe { core::ptr::read_volatile(phys as *const u64) })
    }

    fn write_u64(
        &mut self,
        address: omni8::nebula_memory_contract::PhysAddr,
        value: u64,
    ) -> Result<(), omni8::nebula_memory_contract::MemoryError> {
        let phys = address.get();
        if phys % 8 != 0 {
            return Err(omni8::nebula_memory_contract::MemoryError::Misaligned);
        }
        check_identity_window(phys, 8)?;
        // SAFETY: the checked physical window is identity mapped by the boot page tables.
        unsafe { core::ptr::write_volatile(phys as *mut u64, value) };
        Ok(())
    }

    fn read_bytes(
        &self,
        address: omni8::nebula_memory_contract::PhysAddr,
        output: &mut [u8],
    ) -> Result<(), omni8::nebula_memory_contract::MemoryError> {
        let phys = address.get();
        check_identity_window(phys, output.len())?;
        // SAFETY: both ranges are valid for the duration of this copy and the physical
        // source is within the identity-mapped window.
        unsafe {
            core::ptr::copy_nonoverlapping(phys as *const u8, output.as_mut_ptr(), output.len())
        };
        Ok(())
    }

    fn write_bytes(
        &mut self,
        address: omni8::nebula_memory_contract::PhysAddr,
        input: &[u8],
    ) -> Result<(), omni8::nebula_memory_contract::MemoryError> {
        let phys = address.get();
        check_identity_window(phys, input.len())?;
        // SAFETY: both ranges are valid for the duration of this copy and the physical
        // destination is within the identity-mapped window.
        unsafe {
            core::ptr::copy_nonoverlapping(input.as_ptr(), phys as *mut u8, input.len())
        };
        Ok(())
    }

    fn zero_frame(
        &mut self,
        frame: omni8::nebula_memory_contract::FrameAddr,
    ) -> Result<(), omni8::nebula_memory_contract::MemoryError> {
        let phys = frame.get();
        check_identity_window(phys, PAGE_SIZE as usize)?;
        // SAFETY: the checked physical frame is identity mapped and page aligned.
        unsafe { core::ptr::write_bytes(phys as *mut u8, 0, PAGE_SIZE as usize) };
        Ok(())
    }
}

fn check_identity_window(
    phys: u64,
    length: usize,
) -> Result<(), omni8::nebula_memory_contract::MemoryError> {
    use omni8::nebula_memory_contract::MemoryError;
    let length = u64::try_from(length).map_err(|_| MemoryError::AddressOverflow)?;
    let end = phys.checked_add(length).ok_or(MemoryError::AddressOverflow)?;
    if phys < PAGE_SIZE || end > CEILING {
        return Err(MemoryError::PhysicalAccessFailed);
    }
    Ok(())
}

const USER_WINDOW: UserWindow = UserWindow {
    start: 0x4000_0000,
    end: 0x8000_0000,
};
const USER_CODE: u64 = 0x4000_0000;
const USER_STACK_BASE: u64 = 0x4001_0000;
const USER_STACK_TOP: u64 = USER_STACK_BASE + PAGE_SIZE;
const UNMAPPED_PROBE: u64 = 0x5000_0000;

static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);

/// The kernel half of every address space: low memory read/write (not the null page), the
/// image mapped by section (text RX, rodata R, data+bss RW), then all RAM below `ram_top`
/// read/write/no-execute. No page is both writable and executable.
trait KernelMapper {
    fn map_kernel_range_4k(&mut self, virtual_address: u64, physical_address: u64, length: u64, permissions: Perms) -> Result<(), MapError>;
    fn map_kernel_range_best(&mut self, virtual_address: u64, physical_address: u64, length: u64, permissions: Perms) -> Result<(), MapError>;
}

impl<'a, M: PhysMem, A: FrameSource> KernelMapper for Mapper<'a, M, A> {
    fn map_kernel_range_4k(&mut self, va: u64, pa: u64, len: u64, perms: Perms) -> Result<(), MapError> {
        self.map_range_4k(va, pa, len, perms)
    }
    fn map_kernel_range_best(&mut self, va: u64, pa: u64, len: u64, perms: Perms) -> Result<(), MapError> {
        self.map_range_best(va, pa, len, perms)
    }
}

impl<'a, M: PhysMem, A: FrameSource, const N: usize> KernelMapper
    for OmniAddressSpaceBackend<'a, M, A, N>
{
    fn map_kernel_range_4k(&mut self, va: u64, pa: u64, len: u64, perms: Perms) -> Result<(), MapError> {
        OmniAddressSpaceBackend::map_kernel_range_4k(self, va, pa, len, perms)
    }
    fn map_kernel_range_best(&mut self, va: u64, pa: u64, len: u64, perms: Perms) -> Result<(), MapError> {
        OmniAddressSpaceBackend::map_kernel_range_best(self, va, pa, len, perms)
    }
}

fn build_kernel_map<M: KernelMapper>(m: &mut M, ram_top: u64) -> Result<(), MapError> {
    let (ts, te) = (sym!(__text_start), sym!(__text_end));
    let (rs, re) = (sym!(__rodata_start), sym!(__rodata_end));
    let (ds, de) = (sym!(__data_start), sym!(__data_end));
    let ie = sym!(__image_end);
    m.map_kernel_range_4k(PAGE_SIZE, PAGE_SIZE, ts - PAGE_SIZE, Perms::KERNEL_RW)?;
    m.map_kernel_range_4k(ts, ts, te - ts, Perms::KERNEL_RX)?;
    m.map_kernel_range_4k(rs, rs, re - rs, Perms::KERNEL_RO)?;
    m.map_kernel_range_4k(ds, ds, de - ds, Perms::KERNEL_RW)?;
    m.map_kernel_range_4k(ie, ie, HUGE_SIZE - ie, Perms::KERNEL_RW)?;
    m.map_kernel_range_best(HUGE_SIZE, HUGE_SIZE, ram_top - HUGE_SIZE, Perms::KERNEL_RW)
}
fn read_phys_u32(addr: u64) -> Option<u32> {
    if addr % 4 != 0 || addr < PAGE_SIZE || addr + 4 > CEILING {
        return None;
    }
    // SAFETY: inside the boot identity map (first GiB) and 4-aligned.
    Some(unsafe { core::ptr::read_volatile(addr as *const u32) })
}

#[cfg(any(omni8_native_init, nebula_runtime))]
fn read_phys_u8(addr: u64) -> Option<u8> {
    if addr < PAGE_SIZE || addr >= CEILING {
        return None;
    }
    // SAFETY: inside the boot identity map (first GiB).
    Some(unsafe { core::ptr::read_volatile(addr as *const u8) })
}

/// Returns the highest usable RAM address (2 MiB aligned, below the 1 GiB ceiling).
fn init_memory(info_ptr: u64) -> u64 {
    if info_ptr % 4 != 0 || info_ptr < PAGE_SIZE || info_ptr + INFO_BYTES as u64 > CEILING {
        fail("multiboot info location");
    }
    // SAFETY: range checked against the boot identity map just above.
    let info_bytes = unsafe { core::slice::from_raw_parts(info_ptr as *const u8, INFO_BYTES) };
    let info = match multiboot::parse_info(info_bytes) {
        Ok(i) => i,
        Err(_) => fail("multiboot info"),
    };
    let (maddr, mlen) = match multiboot::validate_map_location(&info, CEILING) {
        Ok(x) => x,
        Err(_) => fail("multiboot map location"),
    };
    // SAFETY: validated to lie inside the identity map.
    let map_bytes = unsafe { core::slice::from_raw_parts(maddr as *const u8, mlen) };
    let mut regions = [Region {
        start: 0,
        end: 0,
        kind: 0,
    }; 64];
    let nreg = match multiboot::parse_map(map_bytes, &mut regions) {
        Ok(n) => n,
        Err(_) => fail("multiboot map"),
    };
    // 16 modules may contribute one image and one name range each, in addition to
    // the Multiboot info, map, command line, loader name and module table.
    let mut reserved = [(0u64, 0u64); 65];
    let nres = match multiboot::reserved_ranges(
        info_ptr,
        info_bytes,
        read_phys_u32,
        &mut reserved[..64],
    ) {
        Ok(n) => n,
        Err(_) => fail("multiboot reserved ranges"),
    };
    // everything below the end of the kernel image is never handed out
    reserved[nres] = (0, sym!(__image_end));
    let mut usable = [(0u64, 0u64); 64];
    let nuse = match multiboot::usable_ranges(
        &regions[..nreg],
        &reserved[..nres + 1],
        CEILING,
        &mut usable,
    ) {
        Ok(n) => n,
        Err(_) => fail("usable ranges"),
    };
    // SAFETY: single CPU; the allocator is only used from the main flow.
    let frames = unsafe { FRAMES.get() };
    // Keep every loader-owned handoff range mapped even when GRUB places modules or names
    // above the highest post-reservation usable fragment. Those ranges remain excluded from
    // the allocator; the mapping ceiling only controls identity-map coverage.
    let ram_top =
        multiboot::mapped_ram_top(&regions[..nreg], &reserved[..nres + 1], CEILING, HUGE_SIZE)
            .unwrap_or_else(|| fail("physical mapping ceiling"));
    for &(s, e) in &usable[..nuse] {
        if s < ram_top {
            frames.add_range(s, e.min(ram_top));
        }
    }
    if ram_top < 4 * HUGE_SIZE || frames.free_frames() < 256 {
        fail("not enough memory");
    }
    out!("OMNI8 BOOT: multiboot ok\n");
    out!(
        "OMNI8 MEM: map parsed regions={} usable_ranges={}\n",
        nreg,
        nuse
    );
    out!(
        "OMNI8 INFO: free_frames={} ram_top={:#x}\n",
        frames.free_frames(),
        ram_top
    );
    ram_top
}

fn init_paging(ram_top: u64) {
    // SAFETY: single CPU, main flow only.
    let frames = unsafe { FRAMES.get() };
    let mut mem = Identity;
    let mut m = match Mapper::new(&mut mem, frames, USER_WINDOW) {
        Ok(m) => m,
        Err(_) => fail("paging root"),
    };
    if build_kernel_map(&mut m, ram_top).is_err() {
        fail("paging map");
    }
    let root = m.root();
    KERNEL_ROOT.store(root, Ordering::SeqCst);
    write_cr3(root);
    out!("OMNI8 PAGING: wx tables active\n");
}

fn selftest_frames() {
    // SAFETY: single CPU, main flow only.
    let f = unsafe { FRAMES.get() };
    let before = f.free_frames();
    let a = f.alloc();
    let b = f.alloc();
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        _ => fail("frame alloc"),
    };
    if a == b
        || a % FRAME_SIZE != 0
        || b % FRAME_SIZE != 0
        || a < sym!(__image_end)
        || f.is_free(a)
        || f.free_frames() != before - 2
    {
        fail("frame alloc invariants");
    }
    if f.free(a).is_err() || f.free(a).is_ok() || f.free(b).is_err() || f.free_frames() != before {
        fail("frame free invariants");
    }
    out!("OMNI8 FRAMES: alloc/free ok\n");
}

fn selftest_page_table_reclamation() {
    // SAFETY: single CPU, main flow only; this temporary root is never loaded into CR3.
    let frames = unsafe { FRAMES.get() };
    let before = frames.free_frames();
    let leaf = frames
        .alloc()
        .unwrap_or_else(|| fail("reclaim leaf allocation"));
    let result = {
        let mut mem = Identity;
        let mut mapper = match Mapper::new(&mut mem, frames, USER_WINDOW) {
            Ok(mapper) => mapper,
            Err(_) => fail("reclaim temporary root"),
        };
        if mapper
            .map_4k(USER_WINDOW.start, leaf, Perms::USER_RW)
            .is_err()
        {
            fail("reclaim user map");
        }
        if mapper.translate(USER_WINDOW.start).map(|t| t.phys) != Some(leaf) {
            fail("reclaim translation");
        }
        if mapper.unmap_4k(USER_WINDOW.start) != Ok(leaf) {
            fail("reclaim unmap");
        }
        mapper.destroy_tables()
    };
    if result.is_err() {
        fail("reclaim page tables");
    }
    if frames.free(leaf).is_err() || frames.free_frames() != before {
        fail("reclaim frame accounting");
    }
    out!("OMNI8 PAGING: page-table reclamation ok\n");
}

// ---- expected-fault self tests -----------------------------------------------------------

fn run_probe(name: &str, vector: u64, error: Option<u64>, cr2: Option<u64>, body: impl FnOnce()) {
    OBS_VALID.store(false, Ordering::SeqCst);
    EXPECT_VECTOR.store(vector, Ordering::SeqCst);
    body();
    EXPECT_VECTOR.store(NO_VECTOR, Ordering::SeqCst);
    let obs = if OBS_VALID.load(Ordering::SeqCst) {
        Some(Observation {
            vector: OBS_VECTOR.load(Ordering::SeqCst),
            error: OBS_ERROR.load(Ordering::SeqCst),
            cr2: OBS_CR2.load(Ordering::SeqCst),
            from_user: OBS_USER.load(Ordering::SeqCst),
        })
    } else {
        None
    };
    match selftest::check(obs, Expectation { vector, error, cr2 }) {
        Ok(()) => out!("OMNI8 TRAP: {} ok\n", name),
        Err(_) => {
            out!("OMNI8 FAIL: trap probe {} mismatch\n", name);
            if let Some(o) = obs {
                out!(
                    "OMNI8   saw vector={} err={:#x} cr2={:#x}\n",
                    o.vector,
                    o.error,
                    o.cr2
                );
            }
            finish(false)
        }
    }
}

fn selftest_traps() {
    // SAFETY: each probe routine is in isr/probe.S; traps are caught by the dispatcher.
    run_probe("breakpoint", 3, None, None, || unsafe { omni8_probe_bp() });
    run_probe("undefined-opcode", 6, None, None, || unsafe {
        omni8_probe_ud()
    });
    run_probe("divide-error", 0, None, None, || unsafe {
        omni8_probe_de()
    });
    let nop = omni8_probe_nop as *const () as usize as u64;
    // write to kernel text: present + write
    run_probe(
        "write-to-text pagefault",
        14,
        Some(0b00011),
        Some(nop),
        || unsafe { omni8_probe_write(nop, 0x90) },
    );
    // execute a no-exec data page: present + instruction fetch
    // SAFETY: single CPU, main flow only.
    let page = match unsafe { FRAMES.get() }.alloc() {
        Some(p) => p,
        None => fail("probe frame"),
    };
    run_probe(
        "exec-from-nx pagefault",
        14,
        Some(0b10001),
        Some(page),
        || unsafe { omni8_probe_exec(page) },
    );
    run_probe(
        "unmapped-read pagefault",
        14,
        Some(0),
        Some(UNMAPPED_PROBE),
        || unsafe { omni8_probe_read(UNMAPPED_PROBE) },
    );
    run_probe("null-read pagefault", 14, Some(0), Some(0), || unsafe {
        omni8_probe_read(0)
    });
    // positive controls: a mapped read, a write to RW memory and a call into text do not trap
    OBS_VALID.store(false, Ordering::SeqCst);
    EXPECT_VECTOR.store(14, Ordering::SeqCst);
    // SAFETY: `page` is a mapped RW frame; the nop routine is executable text.
    unsafe {
        omni8_probe_write(page, 0xA5);
        omni8_probe_read(page);
        omni8_probe_exec(nop);
    }
    EXPECT_VECTOR.store(NO_VECTOR, Ordering::SeqCst);
    if OBS_VALID.load(Ordering::SeqCst) {
        fail("positive control trapped");
    }
    // SAFETY: single CPU, main flow only; `page` was allocated above.
    if unsafe { FRAMES.get() }.free(page).is_err() {
        fail("probe frame free");
    }
    out!("OMNI8 TRAP: positive controls ok\n");
}

// ---- scheduler, timer --------------------------------------------------------------------

fn mask_legacy_pic() {
    let pic = match timer::pic_sequence(0x20, 0x28, 0xFF, 0xFF) {
        Ok(sequence) => sequence,
        Err(_) => fail("early PIC mask sequence"),
    };
    for (port, value) in pic {
        outb(port, value);
    }
}

#[cfg(not(nebula_runtime))]
fn selftest_sched() {
    let sched: &Sched = &KERNEL.sched;
    match selftest::run_order_scenario(sched, &ORDER_LOG) {
        Ok(()) => out!(
            "OMNI8 SCHED: order ok switches={}\n",
            selftest::EXPECTED_SWITCHES
        ),
        Err(_) => fail("scheduler order scenario"),
    }
}

fn selftest_timer() {
    let pic = match timer::pic_sequence(0x20, 0x28, 0xFE, 0xFF) {
        Ok(s) => s,
        Err(_) => fail("pic sequence"),
    };
    let pit = match timer::pit_sequence(100) {
        Ok(s) => s,
        Err(_) => fail("pit sequence"),
    };
    for (p, v) in pic.iter().chain(pit.iter()) {
        outb(*p, *v);
    }
    // SAFETY: the IDT is loaded and IRQ0 is the only unmasked source.
    unsafe { asm!("sti", options(nomem, nostack)) };
    let mut spins = 0u64;
    while TICKS.get() < 5 && spins < 200_000_000 {
        // SAFETY: spin hint.
        unsafe { asm!("pause", options(nomem, nostack, preserves_flags)) };
        spins += 1;
    }
    // SAFETY: mask interrupts again; no preemption is ever performed.
    unsafe { asm!("cli", options(nomem, nostack)) };
    outb(timer::PIC1_DATA, 0xFF);
    outb(timer::PIC2_DATA, 0xFF);
    if TICKS.get() < 5 {
        fail("timer produced no ticks");
    }
    out!("OMNI8 TIMER: ticks ok\n");
}

// ---- tick-driven preemption (variant omni8_preempt) --------------------------------------

#[cfg(omni8_preempt)]
mod preempt_stage {
    use super::*;
use omni8::nebula_interrupt_contract::InterruptController as NebulaInterruptController;
    use core::sync::atomic::AtomicU32;
    use omni_kernel7::sched::{KERNEL_SPACE, RunExit};

    /// Yields each thread must perform because of a timer-raised request.
    const YIELDS_PER_THREAD: u32 = 3;
    const SPIN_GUARD: u64 = 400_000_000;
    static DONE: AtomicU32 = AtomicU32::new(0);
    static TIMED_OUT: AtomicBool = AtomicBool::new(false);

    extern "C" fn worker(_: usize) {
        let mut yields = 0u32;
        let mut spins = 0u64;
        while yields < YIELDS_PER_THREAD {
            // SAFETY: spin hint.
            unsafe { asm!("pause", options(nomem, nostack, preserves_flags)) };
            spins += 1;
            if spins > SPIN_GUARD {
                TIMED_OUT.store(true, Ordering::SeqCst);
                break;
            }
            // Safe point: honour a request raised by the timer interrupt.
            if PREEMPT.take_request() {
                yields += 1;
                let _ = KERNEL.sched.yield_now();
            }
        }
        DONE.fetch_add(1, Ordering::SeqCst);
    }

    pub fn run() {
        let pic = match timer::pic_sequence(0x20, 0x28, 0xFE, 0xFF) {
            Ok(s) => s,
            Err(_) => fail("preempt: pic sequence"),
        };
        let pit = match timer::pit_sequence(100) {
            Ok(s) => s,
            Err(_) => fail("preempt: pit sequence"),
        };
        for t in 0..2 {
            if KERNEL.sched.spawn(KERNEL_SPACE, worker, t).is_err() {
                fail("preempt: spawn");
            }
        }
        for (p, v) in pic.iter().chain(pit.iter()) {
            outb(*p, *v);
        }
        // SAFETY: the IDT is loaded; IRQ0 is the only unmasked source and its handler touches atomics only.
        unsafe { asm!("sti", options(nomem, nostack)) };
        let exit = KERNEL.sched.run(|_| false);
        // SAFETY: mask interrupts again.
        unsafe { asm!("cli", options(nomem, nostack)) };
        outb(timer::PIC1_DATA, 0xFF);
        outb(timer::PIC2_DATA, 0xFF);
        if exit != RunExit::AllDone {
            fail("preempt: scheduler did not finish");
        }
        if TIMED_OUT.load(Ordering::SeqCst) {
            fail("preempt: no timer-driven request arrived");
        }
        if DONE.load(Ordering::SeqCst) != 2 {
            fail("preempt: a thread did not finish");
        }
        if PREEMPT.honoured() != (2 * YIELDS_PER_THREAD) as u64 {
            fail("preempt: honoured request count");
        }
        if PREEMPT.requests() < PREEMPT.honoured() {
            fail("preempt: more yields than requests");
        }
        if KERNEL.sched.live() != 0 {
            fail("preempt: thread slot leaked");
        }
        out!("OMNI8 PREEMPT: tick-driven yields ok\n");
    }
}

// ---- ring 3 ------------------------------------------------------------------------------

#[cfg(omni8_ring3)]
mod ring3 {
    use super::*;
    use omni_kernel7::msr;
    use omni_kernel7::sched::RunExit;
    use omni_kernel7::syscall::{PerCpu, install_kernel};

    // Bootstrap stack before the scheduler starts. Once a user thread is selected,
    // its scheduler-owned stack supplies the isolated lower-half syscall/interrupt stack.
    static SYSCALL_STACK: Global<Stack> = Global::new(Stack::new());
    static PERCPU: Global<PerCpu> = Global::new(PerCpu {
        kernel_rsp: 0,
        user_rsp: 0,
    });
    static IRET: Global<[u64; 5]> = Global::new([0; 5]);

    fn space_hook(space: u16) {
        let root = address_space_root(space)
            .unwrap_or_else(|| fail("unknown or unregistered scheduled address space"));
        write_cr3(root);
    }

    fn thread_hook(thread: omni_kernel7::sched::ThreadId, _space: u16) {
        // The scheduler validates and saves each thread's RSP inside its own stack.
        // Keep the syscall/TSS stack in that same allocation (lower half), otherwise
        // yielding from a syscall makes the saved RSP fail scheduler stack validation.
        let rsp = KERNEL
            .sched
            .syscall_stack_top(thread)
            .unwrap_or_else(|| fail("thread syscall stack"));
        unsafe {
            PERCPU.get().kernel_rsp = rsp as u64;
            let tss = TSS.get().as_mut().map(|t| t.0.set_rsp0(rsp as u64));
            if !matches!(tss, Some(Ok(()))) {
                fail("thread tss rsp0");
            }
        }
    }

    extern "C" fn user_thread(_: usize) {
        let frame = match omni8::usermode::iret_frame(USER_CODE, USER_STACK_TOP, USER_WINDOW) {
            Ok(f) => f,
            Err(_) => fail("iret frame"),
        };
        // SAFETY: single CPU; the frame array is only used here.
        let p = unsafe {
            *IRET.get() = frame;
            IRET.get().as_ptr()
        };
        // SAFETY: the frame was validated; user mappings exist in the loaded address space.
        unsafe { omni8_enter_user(p) }
    }

    pub fn run(ram_top: u64) {
        #[cfg(omni8_user_fault)]
        let (blob_s, blob_e) = (
            sym!(omni8_user_fault_blob_start),
            sym!(omni8_user_fault_blob_end),
        );
        #[cfg(not(omni8_user_fault))]
        let (blob_s, blob_e) = (sym!(omni8_user_blob_start), sym!(omni8_user_blob_end));
        let blob_len = (blob_e - blob_s) as usize;
        if blob_len == 0 || blob_len > PAGE_SIZE as usize {
            fail("user blob size");
        }
        // SAFETY: single CPU, main flow only.
        let frames = unsafe { FRAMES.get() };
        let (code, stack1, stack2) = match (frames.alloc(), frames.alloc(), frames.alloc()) {
            (Some(c), Some(s1), Some(s2)) => (c, s1, s2),
            _ => fail("user frames"),
        };
        // SAFETY: these frames are identity mapped RW; the blob lies in rodata.
        unsafe {
            core::ptr::write_bytes(code as *mut u8, 0, PAGE_SIZE as usize);
            core::ptr::write_bytes(stack1 as *mut u8, 0, PAGE_SIZE as usize);
            core::ptr::write_bytes(stack2 as *mut u8, 0, PAGE_SIZE as usize);
            core::ptr::copy_nonoverlapping(blob_s as *const u8, code as *mut u8, blob_len);
        }
        let mut mem = Identity;
        let root1 = {
            let mut m = match Mapper::new(&mut mem, frames, USER_WINDOW) {
                Ok(m) => m,
                Err(_) => fail("user root 1"),
            };
            if build_kernel_map(&mut m, ram_top).is_err()
                || m.map_4k(USER_CODE, code, Perms::USER_RX).is_err()
                || m.map_4k(USER_STACK_BASE, stack1, Perms::USER_RW).is_err()
            {
                fail("user mappings 1");
            }
            match (
                m.translate(USER_CODE),
                m.translate(USER_STACK_BASE),
                m.translate(sym!(__text_start)),
            ) {
                (Some(c), Some(s), Some(k))
                    if c.user && c.exec && !c.write && s.user && s.write && !s.exec && !k.user => {}
                _ => fail("user mapping permissions 1"),
            }
            m.root()
        };
        let root2 = {
            let mut m = match Mapper::new(&mut mem, frames, USER_WINDOW) {
                Ok(m) => m,
                Err(_) => fail("user root 2"),
            };
            if build_kernel_map(&mut m, ram_top).is_err()
                || m.map_4k(USER_CODE, code, Perms::USER_RX).is_err()
                || m.map_4k(USER_STACK_BASE, stack2, Perms::USER_RW).is_err()
            {
                fail("user mappings 2");
            }
            match (
                m.translate(USER_CODE),
                m.translate(USER_STACK_BASE),
                m.translate(sym!(__text_start)),
            ) {
                (Some(c), Some(s), Some(k))
                    if c.user && c.exec && !c.write && s.user && s.write && !s.exec && !k.user => {}
                _ => fail("user mapping permissions 2"),
            }
            m.root()
        };
        if !register_address_space(1, root1) || !register_address_space(2, root2) {
            fail("address-space root registration");
        }
        if address_space_root(1) != Some(root1) || address_space_root(2) != Some(root2) {
            fail("address-space root registry lookup");
        }
        out!("OMNI8 RING3: two user address spaces registered\n");

        // SAFETY: single CPU; tables are 'static.
        unsafe {
            let syscall_stack_top = SYSCALL_STACK.get().top();
            let tss = TSS.get().as_mut().map(|t| t.0.set_rsp0(syscall_stack_top));
            if !matches!(tss, Some(Ok(()))) {
                fail("tss rsp0");
            }
            let pc = PERCPU.get();
            pc.kernel_rsp = syscall_stack_top;
            pc.user_rsp = 0;
            msr::init_syscall(pc as *mut PerCpu);
            let per_cpu = (pc as *mut PerCpu) as u64;
            if msr::rdmsr(msr::IA32_GS_BASE) != per_cpu
                || msr::rdmsr(msr::IA32_KERNEL_GS_BASE) != per_cpu
            {
                fail("syscall GS base configuration");
            }
        }
        install_kernel(&KERNEL);
        {
            let mut spaces = KERNEL.spaces.lock();
            for id in [1, 2] {
                if spaces.create(id).is_err() {
                    fail("user address-space metadata creation");
                }
                let space = match spaces.get_mut(id) {
                    Some(s) => s,
                    None => fail("user address-space metadata lookup"),
                };
                if space.map(USER_CODE, PAGE_SIZE, UserPerm::R).is_err()
                    || space.map(USER_STACK_BASE, PAGE_SIZE, UserPerm::RW).is_err()
                {
                    fail("user address-space metadata mapping");
                }
            }
        }
        // Bootstrap a connected endpoint pair into independent capability tables.
        let (send_handle, recv_handle) = {
            let mut state = IPC.state.lock();
            let (send, receive) = match state.create_pair(1) {
                Ok(pair) => pair,
                Err(_) => fail("bootstrap IPC channel creation"),
            };
            let cap = match state.table_mut(1).and_then(|table| table.remove(receive)) {
                Some(cap) => cap,
                None => fail("bootstrap IPC capability extraction"),
            };
            let receive_in_space2 = match state.table_mut(2).and_then(|table| table.insert(cap)) {
                Some(handle) => handle,
                None => fail("bootstrap IPC capability installation"),
            };
            (send.0, receive_in_space2.0)
        };
        // The initial process receives the only boot-minted service-registration authority.
        let service_authority = IPC
            .state
            .lock()
            .create_service_authority(1)
            .unwrap_or_else(|_| fail("init service authority creation"));
        // Each process has its own stack frame and private endpoint handle.
        unsafe {
            core::ptr::write_volatile(stack1 as *mut u32, send_handle);
            core::ptr::write_volatile((stack2 + 4) as *mut u32, recv_handle);
            core::ptr::write_volatile((stack1 + 8) as *mut u32, service_authority.0);
        }
        install_syscall_hook(Some(omni8_ipc_syscall_dispatch));
        KERNEL.sched.set_space_hook(Some(space_hook));
        KERNEL.sched.set_thread_hook(Some(thread_hook));
        // Run the receiver first: its first SYS_RECV must observe an empty queue and block.
        let receiver = match KERNEL.sched.spawn(2, user_thread, 0) {
            Ok(t) => t,
            Err(_) => fail("spawn IPC receiver"),
        };
        let sender = match KERNEL.sched.spawn(1, user_thread, 0) {
            Ok(t) => t,
            Err(_) => fail("spawn IPC sender"),
        };
        // Keep PIT ticks active so the finite receive deadline is meaningful. The IRQ handler
        // only updates atomics; scheduling remains cooperative and SYS_SEND performs the wake.
        let pic = match timer::pic_sequence(0x20, 0x28, 0xFE, 0xFF) {
            Ok(s) => s,
            Err(_) => fail("IPC wait: PIC sequence"),
        };
        let pit = match timer::pit_sequence(100) {
            Ok(s) => s,
            Err(_) => fail("IPC wait: PIT sequence"),
        };
        for (p, v) in pic.iter().chain(pit.iter()) {
            outb(*p, *v);
        }
        let exit = KERNEL.sched.run(|_| false);
        unsafe { asm!("cli", options(nomem, nostack)) };
        outb(timer::PIC1_DATA, 0xFF);
        outb(timer::PIC2_DATA, 0xFF);
        write_cr3(KERNEL_ROOT.load(Ordering::SeqCst));
        KERNEL.sched.set_space_hook(None);
        KERNEL.sched.set_thread_hook(None);
        install_syscall_hook(None);
        IPC.cleanup_space(1);
        IPC.cleanup_space(2);
        if IPC.state.lock().live_objects() != 0 {
            fail("IPC objects leaked after space cleanup");
        }
        {
            let mut spaces = KERNEL.spaces.lock();
            if !spaces.destroy(1) || !spaces.destroy(2) {
                fail("user address-space metadata cleanup");
            }
        }
        if !unregister_address_space(1, root1) || !unregister_address_space(2, root2) {
            fail("address-space root unregister");
        }
        if address_space_root(1).is_some() || address_space_root(2).is_some() {
            fail("stale address-space root remained registered");
        }
        if exit != RunExit::AllDone {
            fail("ring3 run did not complete");
        }
        #[cfg(omni8_user_fault)]
        {
            let _ = (sender, receiver);
            fail("ring3 fault program returned instead of faulting");
        }
        #[cfg(not(omni8_user_fault))]
        {
            let sender_exit = KERNEL.sched.exit_code_of(sender).unwrap_or(-999);
            let receiver_exit = KERNEL.sched.exit_code_of(receiver).unwrap_or(-999);
            out!(
                "OMNI8 INFO: sender_exit={} receiver_exit={} user_int={}\n",
                sender_exit,
                receiver_exit,
                USER_INT_SEEN.load(Ordering::SeqCst)
            );
            if sender_exit != 1 || receiver_exit != 2 {
                fail("cross-space IPC process exit codes");
            }
            if !USER_INT_SEEN.load(Ordering::SeqCst) {
                fail("ring3 int 0x81 was not observed from CPL 3");
            }
            out!("OMNI8 RING3: cpl3 syscalls from two spaces ok\n");
            out!("OMNI8 IPC: cross-space send/receive ok\n");
            out!("OMNI8 IPC: blocking receive/wakeup ok\n");
            out!("OMNI8 IPC: cancellation-aware receive ok\n");
            out!("OMNI8 IPC: timeout and peer closure ok\n");
            out!("OMNI8 IPC: user capability transfer/use ok\n");
            out!("OMNI8 IPC: invalid-pointer denial ok\n");
            out!("OMNI8 IPC: capability cleanup ok\n");
            out!("OMNI8 SERVICE: init registration/connect/accept ok\n");
        }
    }
}

// ---- opt-in native initrd ELF execution --------------------------------------------------

#[cfg(omni8_native_init)]
mod native_init_stage {
    use super::*;
    use omni_kernel7::msr;
    use omni_kernel7::sched::RunExit;
    use omni_kernel7::syscall::{PerCpu, SYS_EXIT, SYS_SLEEP, SYS_YIELD, install_kernel};
    use omni8::process_table::{MAX_PROCESSES, ProcessId, ProcessState, ProcessTable};
    use omni11::caps::{ObjectType, Rights};
    use omni11::supervisor::{RestartPolicy, ServiceManifest, ServiceState, Supervisor};

    const INIT_SPACE: u16 = 3;
    const MAX_PROCESS_PAGES: usize = 256;
    const STACK_PAGES: u64 = 2;
    const STACK_TOP: u64 = USER_WINDOW.end - PAGE_SIZE;
    pub const SYS_ROOTFS_READ: u64 = 0x1FD;
    pub const SYS_ROOTFS_LIST: u64 = 0x1FE;
    pub const SYS_ROOTFS_WRITE: u64 = 0x1FF;
    pub const SYS_PROCESS_SPAWN: u64 = 0x1F9;
    pub const SYS_PROCESS_EXEC: u64 = 0x1F8;
    pub const SYS_PROCESS_WAIT: u64 = 0x1FA;
    pub const SYS_SERVICE_MANAGER_REAP: u64 = 0x220;
    pub const SYS_SERVICE_MANAGER_START: u64 = 0x221;
    pub const SYS_SERVICE_SUPERVISE: u64 = 0x1FB;
    pub const SYS_SERVICE_HEARTBEAT: u64 = 0x1FC;
    const ABNORMAL_EXIT_STATUS: i64 = -129;

    #[derive(Clone, Copy)]
    struct ProcessResources {
        space: u16,
        root: u64,
    }

    static PROCESS_RESOURCES: Global<[Option<ProcessResources>; MAX_PROCESSES]> =
        Global::new([None; MAX_PROCESSES]);
    static INITRD_INFO: Global<(u64, u64)> = Global::new((0, 0));

    static SYSCALL_STACK: Global<Stack> = Global::new(Stack::new());
    static PERCPU: Global<PerCpu> = Global::new(PerCpu {
        kernel_rsp: 0,
        user_rsp: 0,
    });
    static PROCESS_TABLE: Global<ProcessTable> = Global::new(ProcessTable::new());
    const MAX_MANAGED_SERVICES: usize = 8;

    #[derive(Clone, Copy)]
    struct ServiceDefinition {
        name: [u8; 32],
        name_len: usize,
        executable: [u8; 128],
        executable_len: usize,
    }

    #[derive(Clone, Copy)]
    struct ServiceRuntime {
        name: [u8; 32],
        name_len: usize,
        pid: u32,
        kill_requested: bool,
    }

    static SERVICE_SUPERVISOR: Global<Supervisor> = Global::new(Supervisor::new());
    /// PID 1 may create exactly one kernel-designated manager child at boot.
    static SERVICE_MANAGER_PID: Global<Option<u32>> = Global::new(None);
    static SERVICE_SUPERVISION_STARTED: Global<bool> = Global::new(false);
    static SERVICE_RUNTIME: Global<[Option<ServiceRuntime>; MAX_MANAGED_SERVICES]> =
        Global::new([None; MAX_MANAGED_SERVICES]);

    /// Adapts the real kernel scheduler to the transactional ELF launcher.
    /// The scheduler's spawn operation is atomic on failure: Sched::spawn reserves a slot
    /// only after finding capacity, and does not publish a partially initialized thread.
    struct InitScheduler;

    impl ProcessScheduler for InitScheduler {
        type Thread = omni_kernel7::sched::ThreadId;
        type Error = omni_kernel7::sched::SchedError;

        fn spawn(
            &mut self,
            space: u16,
            entry: u64,
            stack_pointer: u64,
        ) -> Result<Self::Thread, Self::Error> {
            let process = unsafe { PROCESS_TABLE.get().by_space(space) }
                .ok_or(omni_kernel7::sched::SchedError::InvalidState)?;
            if process.entry() != entry || process.stack_pointer() != stack_pointer {
                return Err(omni_kernel7::sched::SchedError::InvalidState);
            }
            let thread = match KERNEL
                .sched
                .spawn(space, init_thread, process.pid().raw() as usize)
            {
                Ok(thread) => thread,
                Err(error) => {
                    if unsafe { PROCESS_TABLE.get().cancel_reservation(process.pid()) }.is_err() {
                        return Err(omni_kernel7::sched::SchedError::InvalidState);
                    }
                    return Err(error);
                }
            };
            if unsafe { PROCESS_TABLE.get().bind_thread(process.pid(), thread.raw()) }.is_err() {
                let _ = KERNEL.sched.kill(thread);
                let _ = unsafe { PROCESS_TABLE.get().cancel_reservation(process.pid()) };
                return Err(omni_kernel7::sched::SchedError::InvalidState);
            }
            Ok(thread)
        }
    }

    struct PhysicalProcessSink<'a> {
        mapper: Option<Mapper<'a, Identity, FrameAllocator>>,
        count: usize,
        space: u16,
        published: bool,
    }

    impl<'a> PhysicalProcessSink<'a> {
        fn new(mapper: Mapper<'a, Identity, FrameAllocator>, space: u16) -> Self {
            Self {
                mapper: Some(mapper),
                count: 0,
                space,
                published: false,
            }
        }

        fn resource_snapshot(&self) -> Option<ProcessResources> {
            let mapper = self.mapper.as_ref()?;
            if !self.published || self.count == 0 || self.count > MAX_PROCESS_PAGES {
                return None;
            }
            Some(ProcessResources {
                space: self.space,
                root: mapper.root(),
            })
        }

        fn abort_transaction(&mut self) {
            let Some(mapper) = self.mapper.take() else {
                return;
            };
            if self.published {
                let root = mapper.root();
                if !unregister_address_space(self.space, root) {
                    fail("init: unregister address space");
                }
                self.published = false;
            }
            if mapper.destroy_owned_user_space().is_err() {
                fail("init: reclaim user pages and page tables");
            }
            self.count = 0;
        }
    }

    impl PageSink for PhysicalProcessSink<'_> {
        fn map_page(
            &mut self,
            virtual_page: u64,
            flags: u32,
        ) -> Option<&mut [u8; PAGE_SIZE as usize]> {
            if self.count == MAX_PROCESS_PAGES {
                return None;
            }
            let perms = Perms {
                write: flags & 2 != 0,
                exec: flags & 1 != 0,
                user: true,
            };
            let mapper = self.mapper.as_mut()?;
            let phys = mapper.map_allocated_4k(virtual_page, perms).ok()?;
            self.count += 1;
            // SAFETY: the allocator returns RAM below ram_top, which the kernel identity map
            // covers. The frame is exclusively owned by this unpublished process transaction.
            Some(unsafe { &mut *(phys as *mut [u8; PAGE_SIZE as usize]) })
        }
    }

    impl ProcessSink for PhysicalProcessSink<'_> {
        fn begin(&mut self) -> bool {
            self.mapper.is_some() && !self.published
        }

        fn commit(&mut self, _entry: u64, _stack_pointer: u64) -> bool {
            let Some(mapper) = self.mapper.as_ref() else {
                return false;
            };
            if register_address_space(self.space, mapper.root()) {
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

    fn space_hook(space: u16) {
        let root = address_space_root(space).unwrap_or_else(|| fail("init: unknown address space"));
        write_cr3(root);
    }

    fn thread_hook(thread: omni_kernel7::sched::ThreadId, _space: u16) {
        unsafe {
            PROCESS_TABLE
                .get()
                .mark_running(thread.raw())
                .unwrap_or_else(|_| fail("init: process lifecycle transition"));
        }
        let rsp = KERNEL
            .sched
            .syscall_stack_top(thread)
            .unwrap_or_else(|| fail("init: syscall stack"));
        unsafe {
            PERCPU.get().kernel_rsp = rsp as u64;
            let tss = TSS.get().as_mut().map(|t| t.0.set_rsp0(rsp as u64));
            if !matches!(tss, Some(Ok(()))) {
                fail("init: TSS rsp0");
            }
        }
    }

    extern "C" fn init_thread(raw_pid: usize) {
        let pid = ProcessId::from_raw(raw_pid as u32)
            .unwrap_or_else(|| fail("init: invalid process identifier"));
        let process = unsafe { PROCESS_TABLE.get().by_pid(pid) }
            .unwrap_or_else(|| fail("init: process record missing"));
        let frame = match omni8::usermode::iret_frame(
            process.entry(),
            process.stack_pointer(),
            USER_WINDOW,
        ) {
            Ok(frame) => frame,
            Err(_) => fail("init: iret frame"),
        };
        // This frame lives on the scheduler-owned thread stack, never in shared global state.
        unsafe { omni8_enter_user(frame.as_ptr()) }
    }

    pub(super) fn before_syscall(
        frame: &SyscallFrame,
    ) -> Option<(u64, omni_kernel7::sched::ThreadId)> {
        let thread = KERNEL.sched.current()?;
        // The shared IPC dispatcher also serves the earlier ring-3 regression fixture.
        // Only native processes registered in this process table participate in B16 lifecycle
        // accounting; untracked fixture threads must retain the original IPC behavior.
        if unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }.is_none() {
            return None;
        }
        match frame.rax {
            SYS_EXIT => unsafe {
                PROCESS_TABLE
                    .get()
                    .mark_exited(thread.raw(), frame.rdi as i64)
                    .unwrap_or_else(|_| fail("init: process exit transition"));
            },
            SYS_YIELD => unsafe {
                PROCESS_TABLE
                    .get()
                    .mark_runnable(thread.raw())
                    .unwrap_or_else(|_| fail("init: process yield transition"));
            },
            SYS_SLEEP | omni11::sys::SYS_RECV | SYS_PROCESS_WAIT => unsafe {
                PROCESS_TABLE
                    .get()
                    .mark_blocked(thread.raw())
                    .unwrap_or_else(|_| fail("init: process block transition"));
            },
            _ => {}
        }
        Some((frame.rax, thread))
    }

    pub(super) fn after_syscall(number: u64, thread: omni_kernel7::sched::ThreadId) {
        if matches!(
            number,
            SYS_YIELD | SYS_SLEEP | omni11::sys::SYS_RECV | SYS_PROCESS_WAIT
        ) && KERNEL.sched.current() == Some(thread)
        {
            unsafe {
                PROCESS_TABLE
                    .get()
                    .mark_running(thread.raw())
                    .unwrap_or_else(|_| fail("init: process wake transition"));
            }
        }
    }

    fn resource_slot_available() -> bool {
        unsafe { PROCESS_RESOURCES.get().iter().any(Option::is_none) }
    }

    fn remember_resources(resources: ProcessResources) -> bool {
        let slots = unsafe { PROCESS_RESOURCES.get() };
        if slots
            .iter()
            .flatten()
            .any(|item| item.space == resources.space)
        {
            return false;
        }
        let Some(slot) = slots.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = Some(resources);
        true
    }

    fn allocate_space_id() -> Option<u16> {
        (4..MAX_ADDRESS_SPACES as u16).find(|space| address_space_root(*space).is_none())
    }

    fn spawn_syscall(frame: &SyscallFrame) -> i64 {
        if frame.rdx != 0 || frame.r10 != 0 || frame.r8 != 0 || frame.r9 != 0 {
            return -1;
        }
        if frame.rsi == 0 || frame.rsi > omni8::process::MAX_MODULE_NAME as u64 {
            return -1;
        }
        if !resource_slot_available() {
            return -6;
        }
        let Some(thread) = KERNEL.sched.current() else {
            return -17;
        };
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else {
            return -3;
        };
        if parent.state() != ProcessState::Running
            || KERNEL.sched.space_of(thread) != Some(parent.address_space())
        {
            return -17;
        }
        let mut name = [0u8; omni8::process::MAX_MODULE_NAME];
        {
            let spaces = KERNEL.spaces.lock();
            if spaces
                .copy_from_user(
                    &USER_BACKING,
                    parent.address_space(),
                    KERNEL.sched.loaded_space(),
                    frame.rdi,
                    &mut name[..frame.rsi as usize],
                )
                .is_err()
            {
                return -32;
            }
        }
        let module_name = &name[..frame.rsi as usize];
        if !omni8::process::valid_module_name(module_name) {
            return -1;
        }
        let (info_ptr, ram_top) = unsafe { *INITRD_INFO.get() };
        if info_ptr < PAGE_SIZE
            || info_ptr
                .checked_add(INFO_BYTES as u64)
                .is_none_or(|end| end > CEILING)
        {
            return -16;
        }
        // SAFETY: the boot information range was validated before PID 1 entered user mode.
        let info = unsafe { core::slice::from_raw_parts(info_ptr as *const u8, INFO_BYTES) };
        let module = match omni8::modules::find_named(
            info,
            ram_top,
            module_name,
            read_phys_u32,
            read_phys_u8,
        ) {
            Ok(module) => module,
            Err(_) => return -1,
        };
        let module_len = match usize::try_from(module.len()) {
            Ok(length) if length != 0 => length,
            _ => return -1,
        };
        // SAFETY: find_named validated the module range against ram_top and the identity map.
        let bytes = unsafe { core::slice::from_raw_parts(module.start as *const u8, module_len) };
        let image = match omni8::elf::parse(bytes, USER_WINDOW.start, USER_WINDOW.end) {
            Ok(image) => image,
            Err(_) => return -1,
        };
        let stack_pointer = match process::initial_stack_pointer(STACK_TOP, &[], &[]) {
            Ok(pointer) => pointer,
            Err(_) => return -1,
        };
        let Some(space_id) = allocate_space_id() else {
            return -6;
        };
        let pid = match unsafe {
            PROCESS_TABLE
                .get()
                .reserve_child(parent.pid(), space_id, image.entry, stack_pointer)
        } {
            Ok(pid) => pid,
            Err(_) => return -6,
        };
        let stack_bytes = match STACK_PAGES.checked_mul(PAGE_SIZE) {
            Some(length) => length,
            None => {
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -1;
            }
        };
        let stack_start = match STACK_TOP.checked_sub(stack_bytes) {
            Some(start) => start,
            None => {
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -1;
            }
        };
        let loaded = omni8::process::ProcessImage {
            entry: image.entry,
            stack_pointer,
            stack_start,
            stack_pages: STACK_PAGES,
        };
        if !install_space_metadata(space_id, &image, loaded) {
            unsafe {
                let _ = PROCESS_TABLE.get().cancel_reservation(pid);
            }
            return -6;
        }
        let frames = unsafe { FRAMES.get() };
        let mut mem = Identity;
        let mapper = match Mapper::new(&mut mem, frames, USER_WINDOW) {
            Ok(mapper) => mapper,
            Err(_) => {
                let _ = KERNEL.spaces.lock().destroy(space_id);
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -6;
            }
        };
        let mut mapper = mapper;
        if build_kernel_map(&mut mapper, ram_top).is_err() {
            if mapper.destroy_tables().is_err() {
                fail("B17: rollback child kernel mappings");
            }
            let _ = KERNEL.spaces.lock().destroy(space_id);
            unsafe {
                let _ = PROCESS_TABLE.get().cancel_reservation(pid);
            }
            return -6;
        }
        let mut sink = PhysicalProcessSink::new(mapper, space_id);
        let mut scheduler = InitScheduler;
        let launched = match process::launch_process_with_args(
            bytes,
            process::ProcessLaunchOptions {
                window: USER_WINDOW,
                stack_top: STACK_TOP,
                stack_pages: STACK_PAGES,
                space: space_id,
                args: &[],
                env: &[],
            },
            &mut sink,
            &mut scheduler,
        ) {
            Ok(launched) => launched,
            Err(process::LaunchError::Load(_)) => {
                let _ = KERNEL.spaces.lock().destroy(space_id);
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -6;
            }
            // InitScheduler rolls back the process reservation if scheduler publication fails.
            Err(process::LaunchError::Schedule(_)) => {
                let _ = KERNEL.spaces.lock().destroy(space_id);
                return -6;
            }
        };
        let resources = sink
            .resource_snapshot()
            .unwrap_or_else(|| fail("B17: child resource snapshot"));
        if !remember_resources(resources) {
            fail("B17: child resource registry full after publication");
        }
        drop(sink);
        if launched.thread.raw() == 0 || launched.image.entry != image.entry {
            fail("B17: child scheduler publication mismatch");
        }
        out!(
            "OMNI8 PROCESS: spawned PID {} in address space {}\n",
            pid.raw(),
            space_id
        );
        pid.raw() as i64
    }

    fn unpack_process_strings<'a>(
        bytes: &'a [u8],
        output: &mut [&'a [u8]; omni8::process::MAX_PROCESS_ARGUMENTS],
        environment: bool,
    ) -> Result<usize, i64> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if bytes.last() != Some(&0) {
            return Err(-1);
        }
        let mut count = 0usize;
        let mut start = 0usize;
        while start < bytes.len() {
            let relative_end = bytes[start..].iter().position(|byte| *byte == 0).ok_or(-1i64)?;
            let end = start + relative_end;
            let value = &bytes[start..end];
            if value.is_empty()
                || value.len() > omni8::process::MAX_PROCESS_STRING
                || (environment
                    && value
                        .iter()
                        .position(|byte| *byte == b'=')
                        .is_none_or(|index| index == 0))
                || count == output.len()
            {
                return Err(-1);
            }
            output[count] = value;
            count += 1;
            start = end + 1;
        }
        Ok(count)
    }

    fn spawn_file_syscall(frame: &SyscallFrame) -> i64 {
        const MAX_PACKED_VALUES: usize = 512;
        if frame.rsi == 0
            || frame.rsi > 128
            || frame.r10 > MAX_PACKED_VALUES as u64
            || frame.r9 > MAX_PACKED_VALUES as u64
            || (frame.r10 == 0 && frame.rdx != 0)
            || (frame.r10 != 0 && frame.rdx == 0)
            || (frame.r9 == 0 && frame.r8 != 0)
            || (frame.r9 != 0 && frame.r8 == 0)
        {
            return -1;
        }
        let Some(thread) = KERNEL.sched.current() else { return -17; };
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else {
            return -3;
        };
        if parent.state() != ProcessState::Running
            || KERNEL.sched.space_of(thread) != Some(parent.address_space())
        {
            return -17;
        }
        let mut path_storage = [0u8; 128];
        if !USER_BACKING.read(parent.address_space(), frame.rdi, &mut path_storage[..frame.rsi as usize]) {
            return -32;
        }
        let path = &path_storage[..frame.rsi as usize];
        if path[0] != b'/' || path.contains(&0) || path.windows(2).any(|w| w == b"..") {
            return -1;
        }
        let mut packed_args = [0u8; MAX_PACKED_VALUES];
        let mut packed_env = [0u8; MAX_PACKED_VALUES];
        if (frame.r10 != 0 && !USER_BACKING.read(parent.address_space(), frame.rdx, &mut packed_args[..frame.r10 as usize]))
            || (frame.r9 != 0 && !USER_BACKING.read(parent.address_space(), frame.r8, &mut packed_env[..frame.r9 as usize]))
        {
            return -32;
        }
        let mut extra_args: [&[u8]; omni8::process::MAX_PROCESS_ARGUMENTS] = [&[]; omni8::process::MAX_PROCESS_ARGUMENTS];
        let mut env: [&[u8]; omni8::process::MAX_PROCESS_ENVIRONMENT] = [&[]; omni8::process::MAX_PROCESS_ENVIRONMENT];
        let extra_count = match unpack_process_strings(&packed_args[..frame.r10 as usize], &mut extra_args, false) {
            Ok(count) => count,
            Err(error) => return error,
        };
        let env_count = match unpack_process_strings(&packed_env[..frame.r9 as usize], &mut env, true) {
            Ok(count) => count,
            Err(error) => return error,
        };
        if extra_count + 1 > omni8::process::MAX_PROCESS_ARGUMENTS { return -1; }
        let mut args: [&[u8]; omni8::process::MAX_PROCESS_ARGUMENTS] = [&[]; omni8::process::MAX_PROCESS_ARGUMENTS];
        args[0] = path;
        for index in 0..extra_count { args[index + 1] = extra_args[index]; }
        launch_file_process(parent.pid(), path, &args[..extra_count + 1], &env[..env_count])
    }

    /// Launch a filesystem ELF using kernel-owned path/argument slices.
    /// This is the trusted entry point used by PID 1; it never fabricates user pointers.
    fn launch_file_process(parent_pid: ProcessId, path: &[u8], args: &[&[u8]], env: &[&[u8]]) -> i64 {
        if !resource_slot_available() { return -6; }
        if path.is_empty() || path.len() > 128 || path[0] != b'/' || path.contains(&0)
            || path.windows(2).any(|w| w == b"..")
        {
            return -1;
        }
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_pid(parent_pid) }) else { return -3; };
        if parent.state() != ProcessState::Running { return -17; }
        let stack_pointer = match process::initial_stack_pointer(STACK_TOP, args, env) {
            Ok(pointer) => pointer,
            Err(_) => return -1,
        };
        let mut executable = [0u8; 4096];
        let length = match super::root_vfs::read_file(path, &mut executable) {
            Ok(length) if length > 0 => length,
            Ok(_) => return -1,
            Err(super::ata_pio::Error::NotFound) => return -2,
            Err(super::ata_pio::Error::BufferTooSmall) => return -7,
            Err(_) => return -5,
        };
        let bytes = &executable[..length];
        let image = match omni8::elf::parse(bytes, USER_WINDOW.start, USER_WINDOW.end) {
            Ok(image) => image,
            Err(_) => return -8,
        };
        let (info_ptr, ram_top) = unsafe { *INITRD_INFO.get() };
        if info_ptr < PAGE_SIZE
            || info_ptr
                .checked_add(INFO_BYTES as u64)
                .is_none_or(|end| end > CEILING)
        {
            return -16;
        }
        let Some(space_id) = allocate_space_id() else {
            return -6;
        };
        let pid = match unsafe {
            PROCESS_TABLE
                .get()
                .reserve_child(parent_pid, space_id, image.entry, stack_pointer)
        } {
            Ok(pid) => pid,
            Err(_) => return -6,
        };
        let stack_bytes = match STACK_PAGES.checked_mul(PAGE_SIZE) {
            Some(length) => length,
            None => {
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -1;
            }
        };
        let stack_start = match STACK_TOP.checked_sub(stack_bytes) {
            Some(start) => start,
            None => {
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -1;
            }
        };
        let loaded = omni8::process::ProcessImage {
            entry: image.entry,
            stack_pointer,
            stack_start,
            stack_pages: STACK_PAGES,
        };
        if !install_space_metadata(space_id, &image, loaded) {
            unsafe {
                let _ = PROCESS_TABLE.get().cancel_reservation(pid);
            }
            return -6;
        }
        let frames = unsafe { FRAMES.get() };
        let mut mem = Identity;
        let mapper = match Mapper::new(&mut mem, frames, USER_WINDOW) {
            Ok(mapper) => mapper,
            Err(_) => {
                let _ = KERNEL.spaces.lock().destroy(space_id);
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -6;
            }
        };
        let mut mapper = mapper;
        if build_kernel_map(&mut mapper, ram_top).is_err() {
            if mapper.destroy_tables().is_err() {
                fail("B17: rollback child kernel mappings");
            }
            let _ = KERNEL.spaces.lock().destroy(space_id);
            unsafe {
                let _ = PROCESS_TABLE.get().cancel_reservation(pid);
            }
            return -6;
        }
        let mut sink = PhysicalProcessSink::new(mapper, space_id);
        let mut scheduler = InitScheduler;
        let launched = match process::launch_process_with_args(
            bytes,
            process::ProcessLaunchOptions {
                window: USER_WINDOW,
                stack_top: STACK_TOP,
                stack_pages: STACK_PAGES,
                space: space_id,
                args,
                env,
            },
            &mut sink,
            &mut scheduler,
        ) {
            Ok(launched) => launched,
            Err(process::LaunchError::Load(_)) => {
                let _ = KERNEL.spaces.lock().destroy(space_id);
                unsafe {
                    let _ = PROCESS_TABLE.get().cancel_reservation(pid);
                }
                return -6;
            }
            // InitScheduler rolls back the process reservation if scheduler publication fails.
            Err(process::LaunchError::Schedule(_)) => {
                let _ = KERNEL.spaces.lock().destroy(space_id);
                return -6;
            }
        };
        let resources = sink
            .resource_snapshot()
            .unwrap_or_else(|| fail("B17: child resource snapshot"));
        if !remember_resources(resources) {
            fail("B17: child resource registry full after publication");
        }
        drop(sink);
        if launched.thread.raw() == 0 || launched.image.entry != image.entry {
            fail("B17: child scheduler publication mismatch");
        }
        out!(
            "OMNI8 PROCESS: spawned PID {} in address space {}\n",
            pid.raw(),
            space_id
        );
        pid.raw() as i64

    }

    fn wait_syscall(frame: &SyscallFrame) -> i64 {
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
        let Some(thread) = KERNEL.sched.current() else {
            return -17;
        };
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else {
            return -3;
        };
        let Some(child_pid) = ProcessId::from_raw(frame.rdi as u32) else {
            return -1;
        };
        loop {
            let mut child = match unsafe { PROCESS_TABLE.get().by_pid(child_pid) } {
                Some(child) if child.parent() == Some(parent.pid()) => child,
                Some(_) => return -3,
                None => return -1,
            };
            // A fault or scheduler kill bypasses SYS_EXIT. Reconcile its recorded scheduler
            // exit status so a parent cannot wait forever for a dead child.
            if child.state() != ProcessState::Exited {
                if let Some(raw_thread) = child.thread_id() {
                    if let Some(thread_id) = omni_kernel7::sched::ThreadId::from_raw(raw_thread) {
                        if let Some(status) = KERNEL.sched.exit_code_of(thread_id) {
                            unsafe {
                                PROCESS_TABLE
                                    .get()
                                    .mark_exited_by_pid(child_pid, status)
                                    .unwrap_or_else(|_| fail("B17: reconcile waited child exit"));
                            }
                            child = unsafe { PROCESS_TABLE.get().by_pid(child_pid) }
                                .unwrap_or_else(|| fail("B17: waited child record vanished"));
                        }
                    }
                }
            }
            if child.state() == ProcessState::Exited {
                let status = match unsafe { PROCESS_TABLE.get().peek_wait(parent.pid(), child_pid) }
                {
                    Ok(status) => status,
                    Err(_) => return -17,
                };
                let status_bytes = status.to_le_bytes();
                if KERNEL
                    .spaces
                    .lock()
                    .copy_to_user(
                        &USER_BACKING,
                        parent.address_space(),
                        KERNEL.sched.loaded_space(),
                        frame.rsi,
                        &status_bytes,
                    )
                    .is_err()
                {
                    return -32;
                }
                if unsafe { PROCESS_TABLE.get().commit_wait(parent.pid(), child_pid) }.is_err() {
                    return -17;
                }
                out!(
                    "OMNI8 PROCESS: child PID {} exited with status {}\n",
                    child_pid.raw(),
                    status
                );
                return 0;
            }
            if KERNEL.sched.sleep_ticks(1).is_err() {
                return -16;
            }
        }
    }

    fn ensure_root_vfs_mounted() -> bool {
        match super::root_vfs::mount() {
            Ok(true) => {
                out!("NEBULA VFS: mounted FAT32 root at /\n");
                true
            }
            Ok(false) => true,
            Err(_) => {
                out!("NEBULA VFS: root mount failed\n");
                false
            }
        }
    }

    fn rootfs_read_syscall(frame: &SyscallFrame) -> i64 {
        if !ensure_root_vfs_mounted() { return -5; }
        const MAX_PATH: usize = 128;
        const MAX_READ: usize = 4096;
        let path_len = frame.rsi as usize;
        let capacity = frame.r10 as usize;
        if path_len == 0 || path_len > MAX_PATH || capacity == 0 || capacity > MAX_READ {
            return -1;
        }
        let Some(thread) = KERNEL.sched.current() else { return -17; };
        let Some(process) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else {
            return -3;
        };
        let space = process.address_space();
        let mut path = [0u8; MAX_PATH];
        if !USER_BACKING.read(space, frame.rdi, &mut path[..path_len]) {
            return -32;
        }
        let mut data = [0u8; MAX_READ];
        let length = match super::root_vfs::read_file(&path[..path_len], &mut data) {
            Ok(length) => length,
            Err(super::ata_pio::Error::BufferTooSmall) => return -28,
            Err(super::ata_pio::Error::NotFound) => return -2,
            Err(_) => return -5,
        };
        if length > capacity {
            return -28;
        }
        if !USER_BACKING.write(space, frame.rdx, &data[..length]) {
            return -32;
        }
        length as i64
    }

    fn rootfs_list_syscall(frame: &SyscallFrame) -> i64 {
        if !ensure_root_vfs_mounted() { return -5; }
        const MAX_PATH: usize = 128;
        const MAX_LIST: usize = 4096;
        let path_len = frame.rsi as usize;
        let capacity = frame.r10 as usize;
        if path_len > MAX_PATH || capacity == 0 || capacity > MAX_LIST { return -1; }
        let Some(thread) = KERNEL.sched.current() else { return -17; };
        let Some(process) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else { return -3; };
        let space = process.address_space();
        let mut path = [0u8; MAX_PATH];
        if path_len != 0 && !USER_BACKING.read(space, frame.rdi, &mut path[..path_len]) { return -32; }
        let mut data = [0u8; MAX_LIST];
        let length = match super::root_vfs::list_directory(&path[..path_len], &mut data) {
            Ok(length) => length,
            Err(super::ata_pio::Error::BufferTooSmall) => return -28,
            Err(super::ata_pio::Error::NotFound) => return -2,
            Err(_) => return -5,
        };
        if length > capacity { return -28; }
        if !USER_BACKING.write(space, frame.rdx, &data[..length]) { return -32; }
        length as i64
    }

    fn rootfs_write_syscall(frame: &SyscallFrame) -> i64 {
        if !ensure_root_vfs_mounted() { return -5; }
        const MAX_PATH: usize = 128;
        const MAX_WRITE: usize = 4096;
        let path_len = frame.rsi as usize;
        let data_len = frame.r10 as usize;
        if path_len == 0 || path_len > MAX_PATH || data_len == 0 || data_len > MAX_WRITE {
            return -1;
        }
        let Some(thread) = KERNEL.sched.current() else { return -17; };
        let Some(process) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else {
            return -3;
        };
        let space = process.address_space();
        let mut path = [0u8; MAX_PATH];
        let mut data = [0u8; MAX_WRITE];
        if !USER_BACKING.read(space, frame.rdi, &mut path[..path_len])
            || !USER_BACKING.read(space, frame.rdx, &mut data[..data_len]) {
            return -32;
        }
        match super::root_vfs::replace_file(&path[..path_len], &data[..data_len]) {
            Ok(length) => length as i64,
            Err(super::ata_pio::Error::NotFound) => -2,
            Err(super::ata_pio::Error::NoSpace) => -28,
            Err(super::ata_pio::Error::Unsupported) => -95,
            Err(_) => -5,
        }
    }

    pub(super) fn process_syscall(frame: &mut SyscallFrame) {
        frame.rax = match frame.rax {
            SYS_ROOTFS_READ => rootfs_read_syscall(frame),
            SYS_ROOTFS_LIST => rootfs_list_syscall(frame),
            SYS_ROOTFS_WRITE => rootfs_write_syscall(frame),
            SYS_PROCESS_SPAWN => spawn_syscall(frame),
            SYS_PROCESS_EXEC => spawn_file_syscall(frame),
            SYS_PROCESS_WAIT => wait_syscall(frame),
            SYS_SERVICE_MANAGER_REAP => service_manager_reap_syscall(frame),
            SYS_SERVICE_MANAGER_START => service_manager_start_syscall(frame),
            SYS_SERVICE_SUPERVISE => service_supervise_syscall(frame),
            SYS_SERVICE_HEARTBEAT => service_heartbeat_syscall(frame),
            _ => -33,
        } as u64;
    }

    fn service_heartbeat_syscall(frame: &SyscallFrame) -> i64 {
        if frame.rdi != 0
            || frame.rsi != 0
            || frame.rdx != 0
            || frame.r10 != 0
            || frame.r8 != 0
            || frame.r9 != 0
        {
            return -1;
        }
        let Some(thread) = KERNEL.sched.current() else {
            return -17;
        };
        let Some(process) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else {
            return -3;
        };
        if process.state() != ProcessState::Running {
            return -17;
        }
        let pid = process.pid().raw();
        let active = unsafe { SERVICE_RUNTIME.get() };
        let Some(service) = active.iter().flatten().find(|entry| entry.pid == pid).copied() else {
            return -3;
        };
        match unsafe {
            SERVICE_SUPERVISOR
                .get()
                .heartbeat(&service.name[..service.name_len], pid, KERNEL.sched.ticks())
        } {
            Ok(()) => 0,
            Err(_) => {
                out!("OMNI8 SUPERVISOR: rejected heartbeat from PID {}\n", pid);
                -3
            }
        }
    }

    fn service_sleep_tick(parent_thread: omni_kernel7::sched::ThreadId) -> bool {
        if unsafe { PROCESS_TABLE.get().mark_blocked(parent_thread.raw()) }.is_err() {
            out!("OMNI8 SUPERVISOR: parent block transition failed\n");
            return false;
        }
        if KERNEL.sched.sleep_ticks(1).is_err() {
            out!("OMNI8 SUPERVISOR: scheduler tick wait failed\n");
            return false;
        }
        if KERNEL.sched.current() != Some(parent_thread) {
            out!("OMNI8 SUPERVISOR: parent thread did not resume\n");
            return false;
        }
        if unsafe { PROCESS_TABLE.get().mark_running(parent_thread.raw()) }.is_err() {
            out!("OMNI8 SUPERVISOR: parent resume transition failed\n");
            return false;
        }
        true
    }

    /// PID 1 reaps the manager after its service policy reaches a terminal state.
    /// This non-blocking poll keeps the manager's address space and process slot from leaking.
    fn service_manager_reap_syscall(frame: &SyscallFrame) -> i64 {
        if frame.rdi != 0 || frame.rsi != 0 || frame.rdx != 0
            || frame.r10 != 0 || frame.r8 != 0 || frame.r9 != 0 {
            return -1;
        }
        let Some(thread) = KERNEL.sched.current() else { return -17; };
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else { return -3; };
        if parent.pid().raw() != 1 || parent.state() != ProcessState::Running
            || KERNEL.sched.space_of(thread) != Some(parent.address_space())
        {
            return -3;
        }
        let Some(raw_pid) = (unsafe { *SERVICE_MANAGER_PID.get() }) else { return 0; };
        let Some(pid) = ProcessId::from_raw(raw_pid) else { return -1; };
        let Some(record) = (unsafe { PROCESS_TABLE.get().by_pid(pid) }) else { return -3; };
        if record.state() != ProcessState::Exited { return 0; }
        if unsafe { PROCESS_TABLE.get().claim_wait(parent.pid(), pid) }.is_err() {
            return -17;
        }
        reclaim_child_resources(record.address_space());
        if unsafe { PROCESS_TABLE.get().mark_resources_reclaimed(pid) }.is_err()
            || unsafe { PROCESS_TABLE.get().reap(pid) }.is_err() {
            return -17;
        }
        unsafe { *SERVICE_MANAGER_PID.get() = None; }
        out!("OMNI8 SUPERVISOR: background manager reaped PID {}\n", raw_pid);
        1
    }

    /// PID 1 starts one trusted background manager from the mounted root filesystem.
    /// The manager is a normal scheduled process; PID 1 never waits for its lifetime.
    fn service_manager_start_syscall(frame: &SyscallFrame) -> i64 {
        if frame.rdi != 0 || frame.rsi != 0 || frame.rdx != 0
            || frame.r10 != 0 || frame.r8 != 0 || frame.r9 != 0 {
            return -1;
        }
        let Some(thread) = KERNEL.sched.current() else { return -17; };
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_thread(thread.raw()) }) else { return -3; };
        if parent.pid().raw() != 1 || parent.state() != ProcessState::Running
            || KERNEL.sched.space_of(thread) != Some(parent.address_space()) {
            return -3;
        }
        if unsafe { *SERVICE_MANAGER_PID.get() }.is_some() { return -17; }
        let executable = b"/sbin/SERVICE-MANAGER.ELF";
        let args: [&[u8]; 1] = [executable];
        let pid = launch_file_process(parent.pid(), executable, &args, &[]);
        if pid <= 0 { return pid; }
        unsafe { *SERVICE_MANAGER_PID.get() = Some(pid as u32); }
        out!("OMNI8 SUPERVISOR: background manager started PID {}\n", pid);
        pid
    }

    /// The trusted background manager discovers every bounded service manifest and supervises each process independently.
    /// The B11 policy engine owns dependency/restart decisions; this adapter owns real ELF launch,
    /// heartbeat identity, exit reconciliation, and process-resource reclamation.
    fn service_supervise_syscall(frame: &SyscallFrame) -> i64 {
        if frame.rdi != 0
            || frame.rsi != 0
            || frame.rdx != 0
            || frame.r10 != 0
            || frame.r8 != 0
            || frame.r9 != 0
        {
            return -1;
        }
        let Some(parent_thread) = KERNEL.sched.current() else {
            return -17;
        };
        let Some(parent) = (unsafe { PROCESS_TABLE.get().by_thread(parent_thread.raw()) }) else {
            return -3;
        };
        let manager_pid = unsafe { *SERVICE_MANAGER_PID.get() };
        let authorized_test_pid1 = cfg!(nebula_multi_service_test) && parent.pid().raw() == 1;
        if manager_pid != Some(parent.pid().raw()) && !authorized_test_pid1
            || parent.state() != ProcessState::Running
            || KERNEL.sched.space_of(parent_thread) != Some(parent.address_space())
        {
            return -3;
        }
        if unsafe { *SERVICE_SUPERVISION_STARTED.get() } {
            return -17;
        }

        // Reset only the not-yet-started runtime, then load all manifests from the mounted root.
        unsafe {
            *SERVICE_SUPERVISOR.get() = Supervisor::new();
            *SERVICE_RUNTIME.get() = [None; MAX_MANAGED_SERVICES];
        }
        let mut directory = [0u8; 4096];
        let directory_len = match super::root_vfs::list_directory(b"/etc/services", &mut directory) {
            Ok(length) => length,
            Err(_) => return -2,
        };
        let mut definitions: [Option<ServiceDefinition>; MAX_MANAGED_SERVICES] = [None; MAX_MANAGED_SERVICES];
        let mut definition_count = 0usize;
        for entry in directory[..directory_len].split(|byte| *byte == b'\n') {
            if entry.is_empty() || !entry.ends_with(b".conf") {
                continue;
            }
            let filename_name = &entry[..entry.len() - 5];
            if filename_name.is_empty()
                || filename_name.len() > super::service_manifest::MAX_NAME
                || entry.contains(&b'/')
            {
                return -22;
            }
            let mut config_path = [0u8; 160];
            let prefix = b"/etc/services/";
            let path_len = prefix.len() + entry.len();
            if path_len > config_path.len() {
                return -22;
            }
            config_path[..prefix.len()].copy_from_slice(prefix);
            config_path[prefix.len()..path_len].copy_from_slice(entry);
            let mut config_bytes = [0u8; super::service_manifest::MAX_CONFIG_BYTES];
            let config_len = match super::root_vfs::read_file(&config_path[..path_len], &mut config_bytes) {
                Ok(length) => length,
                Err(_) => return -2,
            };
            let manifest = match super::service_manifest::Manifest::parse(&config_bytes[..config_len]) {
                Ok(manifest) => manifest,
                Err(_) => return -22,
            };
            let service_name = &manifest.name[..manifest.name_len];
            if service_name != filename_name || definition_count == MAX_MANAGED_SERVICES {
                return -22;
            }
            let mut definition = ServiceDefinition {
                name: [0; 32],
                name_len: manifest.name_len,
                executable: [0; 128],
                executable_len: manifest.executable_len,
            };
            definition.name[..manifest.name_len].copy_from_slice(service_name);
            definition.executable[..manifest.executable_len]
                .copy_from_slice(&manifest.executable[..manifest.executable_len]);
            let mut dependency_refs: [&[u8]; super::service_manifest::MAX_DEPENDENCIES] =
                [&[]; super::service_manifest::MAX_DEPENDENCIES];
            for index in 0..manifest.dependency_count {
                dependency_refs[index] =
                    &manifest.dependencies[index][..manifest.dependency_lengths[index]];
            }
            let restart = match manifest.restart {
                super::service_manifest::Restart::Never => RestartPolicy::Never,
                super::service_manifest::Restart::OnFailure => RestartPolicy::OnFailure {
                    max_restarts: manifest.max_restarts,
                    initial_backoff: manifest.initial_backoff,
                    max_backoff: manifest.max_backoff,
                },
            };
            let policy_manifest = ServiceManifest {
                name: service_name,
                dependencies: &dependency_refs[..manifest.dependency_count],
                restart,
                health_timeout_ticks: manifest.health_timeout_ticks,
                shutdown_timeout_ticks: manifest.shutdown_timeout_ticks,
            };
            if unsafe { SERVICE_SUPERVISOR.get().add(policy_manifest) }.is_err() {
                return -22;
            }
            definitions[definition_count] = Some(definition);
            definition_count += 1;
        }
        if definition_count == 0
            || unsafe { SERVICE_SUPERVISOR.get().start_order() }.is_err()
        {
            return -22;
        }
        unsafe {
            *SERVICE_SUPERVISION_STARTED.get() = true;
        }
        out!("OMNI8 SUPERVISOR: discovered {} service manifests\n", definition_count);

        loop {
            let now = KERNEL.sched.ticks();

            // Launch every currently dependency-ready service before yielding to user processes.
            while let Some(name) = unsafe { SERVICE_SUPERVISOR.get().next_startable(now) } {
                let service_name = name.as_bytes();
                let Some(definition) = definitions.iter().flatten().find(|definition| {
                    &definition.name[..definition.name_len] == service_name
                }).copied() else {
                    out!("OMNI8 SUPERVISOR: missing executable definition\n");
                    return -17;
                };
                let Some(runtime_slot) = (unsafe { SERVICE_RUNTIME.get() })
                    .iter()
                    .position(Option::is_none)
                else {
                    return -28;
                };
                let executable = &definition.executable[..definition.executable_len];
                let service_args: [&[u8]; 1] = [executable];
                let raw_pid = launch_file_process(parent.pid(), executable, &service_args, &[]);
                if raw_pid <= 0 {
                    out!("OMNI8 SUPERVISOR: {} spawn failed status {}\n",
                        core::str::from_utf8(service_name).unwrap_or("service"), raw_pid);
                    return raw_pid;
                }
                let pid = raw_pid as u32;
                if unsafe { SERVICE_SUPERVISOR.get().mark_started(service_name, pid, now) }.is_err() {
                    out!("OMNI8 SUPERVISOR: policy refused started PID {}\n", pid);
                    return -17;
                }
                let mut runtime = ServiceRuntime {
                    name: [0; 32],
                    name_len: service_name.len(),
                    pid,
                    kill_requested: false,
                };
                runtime.name[..service_name.len()].copy_from_slice(service_name);
                unsafe { SERVICE_RUNTIME.get()[runtime_slot] = Some(runtime); }
                out!("OMNI8 SUPERVISOR: started {} PID {}\n",
                    core::str::from_utf8(service_name).unwrap_or("service"), pid);
            }

            // Reconcile every child independently; one service exiting never overwrites another PID.
            for index in 0..MAX_MANAGED_SERVICES {
                let Some(active) = (unsafe { SERVICE_RUNTIME.get()[index] }) else {
                    continue;
                };
                let Some(pid) = ProcessId::from_raw(active.pid) else {
                    out!("OMNI8 SUPERVISOR: invalid active PID\n");
                    return -17;
                };
                let mut record = match unsafe { PROCESS_TABLE.get().by_pid(pid) } {
                    Some(record) => record,
                    None => {
                        out!("OMNI8 SUPERVISOR: process record missing PID {}\n", active.pid);
                        return -17;
                    }
                };
                if record.state() != ProcessState::Exited {
                    if let Some(raw_thread) = record.thread_id() {
                        if let Some(thread_id) = omni_kernel7::sched::ThreadId::from_raw(raw_thread) {
                            if let Some(status) = KERNEL.sched.exit_code_of(thread_id) {
                                if unsafe { PROCESS_TABLE.get().mark_exited_by_pid(pid, status) }.is_err() {
                                    out!("OMNI8 SUPERVISOR: exit reconciliation failed PID {}\n", active.pid);
                                    return -17;
                                }
                                record = match unsafe { PROCESS_TABLE.get().by_pid(pid) } {
                                    Some(record) => record,
                                    None => return -17,
                                };
                            }
                        }
                    }
                }
                if record.state() == ProcessState::Exited {
                    let status = record.exit_status().unwrap_or(ABNORMAL_EXIT_STATUS);
                    let service_name = &active.name[..active.name_len];
                    let state = match unsafe {
                        SERVICE_SUPERVISOR.get().process_exited(service_name, active.pid, status == 0, now)
                    } {
                        Ok(state) => state,
                        Err(_) => {
                            out!("OMNI8 SUPERVISOR: policy rejected exit PID {}\n", active.pid);
                            return -17;
                        }
                    };
                    if unsafe { PROCESS_TABLE.get().claim_wait(parent.pid(), pid) }.is_err() {
                        out!("OMNI8 SUPERVISOR: child wait claim failed PID {}\n", active.pid);
                        return -17;
                    }
                    reclaim_child_resources(record.address_space());
                    if unsafe { PROCESS_TABLE.get().mark_resources_reclaimed(pid) }.is_err()
                        || unsafe { PROCESS_TABLE.get().reap(pid) }.is_err()
                    {
                        out!("OMNI8 SUPERVISOR: process resource reclamation failed PID {}\n", active.pid);
                        return -17;
                    }
                    unsafe { SERVICE_RUNTIME.get()[index] = None; }
                    out!("OMNI8 SUPERVISOR: {} PID {} exited status {} state {:?}\n",
                        core::str::from_utf8(service_name).unwrap_or("service"), active.pid, status, state);
                }
            }

            // Enforce health deadlines against the exact service/PID pair reported by policy.
            if let Some((name, pid)) = unsafe { SERVICE_SUPERVISOR.get().health_timeout(now) } {
                let service_name = name.as_bytes();
                if let Some(index) = (unsafe { SERVICE_RUNTIME.get() })
                    .iter()
                    .position(|entry| entry.is_some_and(|entry| entry.pid == pid))
                {
                    let active = unsafe { SERVICE_RUNTIME.get()[index] }.unwrap();
                    if !active.kill_requested {
                        if let Some(record) = unsafe {
                            PROCESS_TABLE.get().by_pid(ProcessId::from_raw(pid).unwrap())
                        } {
                            if let Some(raw_thread) = record.thread_id() {
                                if let Some(thread_id) = omni_kernel7::sched::ThreadId::from_raw(raw_thread) {
                                    if KERNEL.sched.kill(thread_id).is_err() {
                                        out!("OMNI8 SUPERVISOR: scheduler kill failed PID {}\n", pid);
                                        return -17;
                                    }
                                    unsafe { SERVICE_RUNTIME.get()[index].as_mut().unwrap().kill_requested = true; }
                                    out!("OMNI8 SUPERVISOR: {} health deadline expired; terminating PID {}\n",
                                        core::str::from_utf8(service_name).unwrap_or("service"), pid);
                                }
                            }
                        }
                    }
                }
            }

            unsafe { SERVICE_SUPERVISOR.get().reconcile_dependency_failures(); }
            let mut all_terminal = true;
            let mut any_failed = false;
            for definition in definitions.iter().flatten() {
                let service_name = &definition.name[..definition.name_len];
                match unsafe { SERVICE_SUPERVISOR.get().state(service_name) } {
                    Ok(ServiceState::Stopped) => {}
                    Ok(ServiceState::Failed) => any_failed = true,
                    Ok(_) | Err(_) => all_terminal = false,
                }
            }
            if all_terminal {
                if any_failed {
                    out!("OMNI8 SUPERVISOR: one or more services exhausted policy\n");
                    return 1;
                }
                out!("OMNI8 SUPERVISOR: all services stopped cleanly\n");
                return 0;
            }
            if !service_sleep_tick(parent_thread) {
                return -17;
            }
        }
    }

    fn reclaim_address_space(resources: ProcessResources) {
        if !unregister_address_space(resources.space, resources.root) {
            fail("B17: address-space root unregister");
        }
        let frames = unsafe { FRAMES.get() };
        let mut mem = Identity;
        let mapper = Mapper::from_root(&mut mem, frames, resources.root, USER_WINDOW)
            .unwrap_or_else(|_| fail("B17: reopen address space for teardown"));
        if mapper.destroy_owned_user_space().is_err() {
            fail("B17: reclaim process user pages and page tables");
        }
    }

    fn reclaim_child_resources(space_id: u16) {
        let resources = {
            let slots = unsafe { PROCESS_RESOURCES.get() };
            let Some(item) = slots.iter().flatten().find(|item| item.space == space_id) else {
                fail("B17: child resource record missing");
            };
            *item
        };
        IPC.cleanup_space(space_id);
        if !KERNEL.spaces.lock().destroy(space_id) {
            fail("B17: child user metadata missing during teardown");
        }
        reclaim_address_space(resources);
        let slots = unsafe { PROCESS_RESOURCES.get() };
        let Some(slot) = slots
            .iter_mut()
            .find(|slot| slot.is_some_and(|item| item.space == space_id))
        else {
            fail("B17: child resource record vanished");
        };
        *slot = None;
    }

    fn cleanup_child_processes(init_pid: ProcessId) {
        let snapshot = unsafe { PROCESS_TABLE.get().snapshot() };
        // Slots are allocated after their parents, so reverse order is child-before-parent.
        for record in snapshot.iter().rev().flatten().copied() {
            if record.pid() == init_pid {
                continue;
            }
            if record.state() != ProcessState::Exited {
                unsafe {
                    PROCESS_TABLE
                        .get()
                        .mark_exited_by_pid(record.pid(), ABNORMAL_EXIT_STATUS)
                        .unwrap_or_else(|_| fail("B17: reconcile child exit"));
                }
            }
            reclaim_child_resources(record.address_space());
            unsafe {
                PROCESS_TABLE
                    .get()
                    .mark_resources_reclaimed(record.pid())
                    .unwrap_or_else(|_| fail("B17: mark child resources reclaimed"));
            }
        }
        for record in snapshot.iter().rev().flatten().copied() {
            if record.pid() != init_pid {
                unsafe {
                    PROCESS_TABLE
                        .get()
                        .reap(record.pid())
                        .unwrap_or_else(|_| fail("B17: child reaping order"));
                }
            }
        }
    }

    fn install_space_metadata(
        space_id: u16,
        image: &omni8::elf::ElfImage,
        loaded: omni8::process::ProcessImage,
    ) -> bool {
        if image.segment_count + 1 > omni_kernel7::uaccess::MAX_REGIONS {
            return false;
        }
        let mut spaces = KERNEL.spaces.lock();
        if spaces.create(space_id).is_err() {
            return false;
        }
        let mapped = if let Some(space) = spaces.get_mut(space_id) {
            let mut ok = true;
            for segment in &image.segments[..image.segment_count] {
                let start = segment.virtual_address & !(PAGE_SIZE - 1);
                let end = match segment
                    .virtual_address
                    .checked_add(segment.memory_size)
                    .and_then(|value| value.checked_add(PAGE_SIZE - 1))
                {
                    Some(value) => value & !(PAGE_SIZE - 1),
                    None => {
                        ok = false;
                        break;
                    }
                };
                let perm = if segment.flags & 2 != 0 {
                    UserPerm::RW
                } else {
                    UserPerm::R
                };
                if space.map(start, end - start, perm).is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                let stack_len = loaded.stack_pages.checked_mul(PAGE_SIZE);
                ok = stack_len.is_some_and(|length| {
                    space.map(loaded.stack_start, length, UserPerm::RW).is_ok()
                });
            }
            ok
        } else {
            false
        };
        if !mapped {
            let _ = spaces.destroy(space_id);
        }
        mapped
    }

    pub fn run(ram_top: u64, info_ptr: u64) {
        if info_ptr < PAGE_SIZE
            || info_ptr
                .checked_add(INFO_BYTES as u64)
                .is_none_or(|end| end > CEILING)
        {
            fail("init: multiboot info bounds");
        }
        unsafe {
            *INITRD_INFO.get() = (info_ptr, ram_top);
        }
        let info = unsafe { core::slice::from_raw_parts(info_ptr as *const u8, INFO_BYTES) };
        let module = match omni8::modules::find_named(
            info,
            ram_top,
            b"omni-init",
            read_phys_u32,
            read_phys_u8,
        ) {
            Ok(module) => module,
            Err(_) => fail("init: omni-init module missing or invalid"),
        };
        out!("OMNI8 INITRD: omni-init discovered\n");
        let module_len = match usize::try_from(module.len()) {
            Ok(len) if len != 0 => len,
            _ => fail("init: module length"),
        };
        // SAFETY: module descriptor and range were validated against the boot identity map.
        let bytes = unsafe { core::slice::from_raw_parts(module.start as *const u8, module_len) };
        let image = match omni8::elf::parse(bytes, USER_WINDOW.start, USER_WINDOW.end) {
            Ok(image) => image,
            Err(_) => fail("init: ELF64 validation"),
        };
        let pid = unsafe {
            PROCESS_TABLE
                .get()
                .reserve_init(
                    INIT_SPACE,
                    image.entry,
                    process::initial_stack_pointer(STACK_TOP, &[], &[])
                        .unwrap_or_else(|_| fail("init: initial stack pointer")),
                )
                .unwrap_or_else(|_| fail("init: reserve PID 1"))
        };
        if pid.raw() != 1 {
            fail("init: PID 1 identity");
        }

        let frames = unsafe { FRAMES.get() };
        let mut mem = Identity;
        let mut mapper = match Mapper::new(&mut mem, frames, USER_WINDOW) {
            Ok(mapper) => mapper,
            Err(_) => fail("init: address-space root"),
        };
        if build_kernel_map(&mut mapper, ram_top).is_err() {
            if mapper.destroy_tables().is_err() {
                fail("init: rollback kernel map");
            }
            fail("init: kernel mappings");
        }
        let mut sink = PhysicalProcessSink::new(mapper, INIT_SPACE);
        let mut scheduler = InitScheduler;
        let launched = match process::launch_process_with_args(
            bytes,
            process::ProcessLaunchOptions {
                window: USER_WINDOW,
                stack_top: STACK_TOP,
                stack_pages: STACK_PAGES,
                space: INIT_SPACE,
                args: &[],
                env: &[],
            },
            &mut sink,
            &mut scheduler,
        ) {
            Ok(launched) => launched,
            Err(process::LaunchError::Load(_)) => {
                unsafe {
                    PROCESS_TABLE
                        .get()
                        .cancel_reservation(pid)
                        .unwrap_or_else(|_| fail("init: rollback PID 1 reservation"));
                }
                fail("init: transactional ELF load");
            }
            Err(process::LaunchError::Schedule(_)) => {
                fail("init: scheduler rejected PID 1");
            }
        };
        let loaded = launched.image;
        let thread = launched.thread;
        out!("OMNI8 INIT: transactional scheduler launch committed\n");
        let mapper = sink
            .mapper
            .as_ref()
            .unwrap_or_else(|| fail("init: committed mapper missing"));
        let entry_mapping = mapper
            .translate(loaded.entry)
            .unwrap_or_else(|| fail("init: ELF entry mapping missing"));
        if !entry_mapping.user || !entry_mapping.exec {
            fail("init: ELF entry permissions");
        }
        let registered_root =
            address_space_root(INIT_SPACE).unwrap_or_else(|| fail("init: committed root missing"));
        if registered_root != mapper.root() {
            fail("init: committed root mismatch");
        }
        out!(
            "OMNI8 INFO: init_space={} root={:#x} entry_phys={:#x}\n",
            INIT_SPACE,
            registered_root,
            entry_mapping.phys
        );
        out!("OMNI8 INIT: ELF64 image loaded into physical user pages\n");
        if !install_space_metadata(INIT_SPACE, &image, loaded) {
            fail("init: install PID 1 user metadata");
        }
        let init_resources = sink
            .resource_snapshot()
            .unwrap_or_else(|| fail("init: process resource snapshot"));
        // Drop the mapper's exclusive frame-allocator borrow before PID 1 can spawn children.
        drop(sink);
        let authority = IPC
            .state
            .lock()
            .create_service_authority(INIT_SPACE)
            .unwrap_or_else(|_| fail("init: service authority"));
        if !USER_BACKING.write(INIT_SPACE, STACK_TOP - 4, &authority.0.to_le_bytes()) {
            fail("init: pass service authority");
        }
        let cancel_handle = IPC
            .state
            .lock()
            .create_cancel(INIT_SPACE)
            .unwrap_or_else(|_| fail("init: shutdown cancellation capability"));
        if !USER_BACKING.write(INIT_SPACE, STACK_TOP - 8, &cancel_handle.0.to_le_bytes()) {
            fail("init: pass shutdown cancellation capability");
        }
        unsafe {
            let syscall_stack_top = SYSCALL_STACK.get().top();
            let tss = TSS.get().as_mut().map(|t| t.0.set_rsp0(syscall_stack_top));
            if !matches!(tss, Some(Ok(()))) {
                fail("init: initial TSS rsp0");
            }
            let pc = PERCPU.get();
            pc.kernel_rsp = syscall_stack_top;
            pc.user_rsp = 0;
            msr::init_syscall(pc as *mut PerCpu);
            let per_cpu = (pc as *mut PerCpu) as u64;
            if msr::rdmsr(msr::IA32_GS_BASE) != per_cpu
                || msr::rdmsr(msr::IA32_KERNEL_GS_BASE) != per_cpu
            {
                fail("init: syscall GS base");
            }
        }
        install_kernel(&KERNEL);
        install_syscall_hook(Some(omni8_ipc_syscall_dispatch));
        KERNEL.sched.set_space_hook(Some(space_hook));
        KERNEL.sched.set_thread_hook(Some(thread_hook));
        let pic = match timer::pic_sequence(0x20, 0x28, 0xFE, 0xFF) {
            Ok(sequence) => sequence,
            Err(_) => fail("init: PIC sequence"),
        };
        let pit = match timer::pit_sequence(100) {
            Ok(sequence) => sequence,
            Err(_) => fail("init: PIT sequence"),
        };
        for (port, value) in pic.iter().chain(pit.iter()) {
            outb(*port, *value);
        }
        unsafe { asm!("sti", options(nomem, nostack)) };
        let start_ticks = KERNEL.sched.ticks();
        #[cfg(all(test_exit, not(omni8_rootfs)))]
        let shutdown_after_ticks = if cfg!(omni8_service_supervision) {
            100
        } else {
            3
        };
        #[cfg(all(test_exit, not(omni8_rootfs)))]
        let mut test_shutdown_sent = false;
        let exit = KERNEL.sched.run(|sched| {
            #[cfg(all(test_exit, not(omni8_rootfs)))]
            if !test_shutdown_sent
                && sched.ticks().saturating_sub(start_ticks) >= shutdown_after_ticks
            {
                let record = unsafe { PROCESS_TABLE.get().by_pid(pid) }
                    .unwrap_or_else(|| fail("init: PID 1 record vanished"));
                if record.state() != ProcessState::Blocked || sched.live() != 1 {
                    fail("init: PID 1 did not persist in blocked state");
                }
                if !cfg!(omni8_rootfs) && IPC.services.lock().registered() != 1 {
                    fail("init: service registration missing before PID 1 wait");
                }
                out!("OMNI8 INIT: PID 1 registered its service from ring 3\n");
                out!("OMNI8 INIT: PID 1 persisted while awaiting IPC\n");
                let mut state = IPC.state.lock();
                let (object, _) = state
                    .resolve(
                        INIT_SPACE,
                        cancel_handle,
                        ObjectType::Cancellation,
                        Rights::SIGNAL,
                    )
                    .unwrap_or_else(|_| fail("init: resolve shutdown capability"));
                state.signal_cancel(object, &KERNEL.sched);
                test_shutdown_sent = true;
            }
            // Event-driven idle: halt until an interrupt or IPC wakeup makes work runnable.
            unsafe { asm!("sti; hlt", options(nomem, nostack)) };
            true
        });
        unsafe { asm!("cli", options(nomem, nostack)) };
        outb(timer::PIC1_DATA, 0xFF);
        outb(timer::PIC2_DATA, 0xFF);
        write_cr3(KERNEL_ROOT.load(Ordering::SeqCst));
        KERNEL.sched.set_space_hook(None);
        KERNEL.sched.set_thread_hook(None);
        install_syscall_hook(None);
        if exit != RunExit::AllDone {
            fail("init: PID 1 did not exit cleanly");
        }
        let before_reconcile = unsafe { PROCESS_TABLE.get().by_pid(pid) }
            .unwrap_or_else(|| fail("init: exited PID 1 record missing"));
        // Normal SYS_EXIT records the status in the process table before the scheduler
        // switches away. Consult the scheduler's bounded exit log only for abnormal exits
        // (faults/kills) that bypass that syscall transition.
        let scheduler_exit = if before_reconcile.state() == ProcessState::Exited {
            before_reconcile
                .exit_status()
                .unwrap_or_else(|| fail("init: normal process exit status missing"))
        } else {
            KERNEL
                .sched
                .exit_code_of(thread)
                .unwrap_or_else(|| fail("init: scheduler exit record missing"))
        };
        if before_reconcile.state() != ProcessState::Exited {
            // Trap faults and scheduler kills bypass the ordinary SYS_EXIT syscall hook.
            unsafe {
                PROCESS_TABLE
                    .get()
                    .mark_exited(thread.raw(), scheduler_exit)
                    .unwrap_or_else(|_| fail("init: reconcile abnormal process exit"));
            }
        }
        let exited = unsafe { PROCESS_TABLE.get().by_pid(pid) }
            .unwrap_or_else(|| fail("init: reconciled PID 1 record missing"));
        if scheduler_exit != 42
            || exited.state() != ProcessState::Exited
            || exited.exit_status() != Some(scheduler_exit)
        {
            fail("init: PID 1 exit status mismatch");
        }
        cleanup_child_processes(pid);
        if !cfg!(omni8_rootfs) && IPC.services.lock().registered() != 1 {
            fail("init: ring-3 service registration missing");
        }
        IPC.cleanup_space(INIT_SPACE);
        if IPC.services.lock().registered() != 0 || IPC.state.lock().live_objects() != 0 {
            fail("init: service/capability cleanup");
        }
        if !KERNEL.spaces.lock().destroy(INIT_SPACE) {
            fail("init: destroy user metadata");
        }
        reclaim_address_space(init_resources);
        if address_space_root(INIT_SPACE).is_some() {
            fail("init: address-space root leaked");
        }
        unsafe {
            PROCESS_TABLE
                .get()
                .mark_resources_reclaimed(pid)
                .unwrap_or_else(|_| fail("init: mark PID 1 resources reclaimed"));
            let reaped = PROCESS_TABLE
                .get()
                .reap(pid)
                .unwrap_or_else(|_| fail("init: reap PID 1"));
            if reaped.exit_status() != Some(42) || PROCESS_TABLE.get().process_count() != 0 {
                fail("init: process table cleanup");
            }
        }
        out!("OMNI8 INIT: PID 1 gracefully shut down and resources reclaimed\n");
    }
}

// ---- entry -------------------------------------------------------------------------------

/// Called from boot.S in 64-bit mode on the boot stack.
#[unsafe(no_mangle)]
pub extern "C" fn omni8_main(magic: u32, info: u32) -> ! {
    // SAFETY: clear CR0.TS so SSE use cannot fault with #NM (no lazy FPU switching exists).
    unsafe { asm!("clts", options(nomem, nostack)) };
    out!("OMNI8 BOOT: start\n");
    if multiboot::check_magic(magic).is_err() {
        fail("boot magic");
    }
    // the boot stack must lie inside the image mapping that will be installed
    let sp: u64;
    // SAFETY: reading rsp.
    unsafe { asm!("mov {}, rsp", out(reg) sp, options(nomem, nostack, preserves_flags)) };
    if sp > sym!(omni8_boot_stack_top) || sp < sym!(__data_start) {
        fail("boot stack placement");
    }
    #[cfg(omni8_ring3)]
    out!("OMNI8 VARIANT: ring3\n");
    #[cfg(omni8_preempt)]
    out!("OMNI8 VARIANT: preempt\n");
    #[cfg(nebula_process_test)]
    out!("OMNI8 VARIANT: nebula-spawn\n");
    #[cfg(nebula_supervision_test)]
    out!("OMNI8 VARIANT: nebula-supervision\n");
    #[cfg(nebula_graceful_stop_test)]
    out!("OMNI8 VARIANT: nebula-graceful-stop\n");
    #[cfg(nebula_multi_service_test)]
    out!("OMNI8 VARIANT: nebula-multi-service\n");
    #[cfg(all(
        nebula_runtime,
        not(any(
            nebula_process_test,
            nebula_supervision_test,
            nebula_graceful_stop_test,
            nebula_multi_service_test
        ))
    ))]
    out!("OMNI8 VARIANT: nebula-runtime\n");
    #[cfg(not(any(omni8_ring3, omni8_preempt, nebula_runtime)))]
    out!("OMNI8 VARIANT: base\n");
    let ram_top = init_memory(info as u64);
    install_gdt_tss();
    install_idt();
    // New scheduler contexts start with IF set; remap and mask the legacy PIC before any thread runs.
    mask_legacy_pic();
    #[cfg(omni8_fault_trap)]
    {
        // SAFETY: deliberate: nothing expects this #UD, so the fatal path must run.
        unsafe { asm!("ud2", options(nomem, nostack)) };
    }
    init_paging(ram_top);
    selftest_frames();
    selftest_page_table_reclamation();
    selftest_traps();
    #[cfg(not(nebula_runtime))]
    selftest_sched();
    selftest_timer();
    #[cfg(nebula_runtime)]
    nebula_runtime::run(ram_top, info as u64);
    #[cfg(ata_pio_test)]
    ata_pio::run_test();
    #[cfg(omni8_preempt)]
    preempt_stage::run();
    #[cfg(omni8_ring3)]
    ring3::run(ram_top);
    #[cfg(omni8_native_init)]
    native_init_stage::run(ram_top, info as u64);
    #[cfg(not(omni8_ring3))]
    let _ = ram_top;
    finish(true)
}
