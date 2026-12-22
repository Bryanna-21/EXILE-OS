//! Per-CPU state, GS base and per-CPU descriptors (Mission C5). SPDX-License-Identifier: Apache-2.0
//!
//! Every CPU owns one [`CpuLocal`] slot in a static table. All fields are atomics, so slots can
//! be read by other CPUs (IPI routing, accounting) through shared references without `unsafe`.
//! `IA32_GS_BASE` points at the CPU's own slot and `gs:[0]` holds the slot's address, so
//! [`current`] is one memory load. The BSP keeps the GDT/TSS the C2 boot path installed; every AP
//! gets its own GDT, TSS, IST stacks and boot stack built with the existing `stacks::prepare` /
//! `gdt` facilities. All CPUs share the BSP's IDT (it is read-only after boot).
//!
//! Before [`install_gs`] runs on the BSP, [`current`] returns slot 0, so early code that takes a
//! lock or reads a counter is well-defined.
use super::{CpuId, MAX_CPUS, SmpError};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub const GS_BASE_MSR: u32 = 0xC000_0101;
/// Offset of the self pointer (`gs:[0]`).
pub const OFF_SELF: usize = 0;
pub const AP_STACK_SIZE: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CpuState {
    Offline = 0,
    Starting = 1,
    Online = 2,
    Failed = 3,
    Stopped = 4,
    /// Removed from scheduler placement while a safe offline transition is in progress.
    Draining = 5,
    /// Stop IPI delivery may be pending; this CPU must not be republished online.
    StopRequested = 6,
}

impl CpuState {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Starting,
            2 => Self::Online,
            3 => Self::Failed,
            4 => Self::Stopped,
            5 => Self::Draining,
            6 => Self::StopRequested,
            _ => Self::Offline,
        }
    }
}

#[repr(C, align(64))]
pub struct CpuLocal {
    /// Address of this slot. Must stay the first field: `gs:[0]`.
    pub self_ptr: AtomicUsize,
    pub cpu_id: AtomicU32,
    pub apic_id: AtomicU32,
    pub kernel_stack_top: AtomicU64,
    /// Opaque id of the thread running here (0 = none / idle).
    pub current_thread: AtomicU64,
    pub preempt_count: AtomicU32,
    pub irq_depth: AtomicU32,
    pub need_resched: AtomicBool,
    pub state: AtomicU8,
    /// Local timer interrupts taken.
    pub timer_ticks: AtomicU64,
    /// IPIs handled, indexed by `vector - 0xF0`.
    pub ipi_handled: [AtomicU64; 8],
    pub ipi_sent: [AtomicU64; 8],
    /// Timer ticks the scheduler has accounted on this CPU.
    pub sched_ticks: AtomicU64,
    /// CR3 root currently published by the architecture switch owner.
    /// Kernel roots are published too; reclamation compares against user-space roots.
    /// Appended to preserve all existing GS-relative field offsets.
    pub active_cr3: AtomicU64,
    /// SYSCALL entry scratch: saved user RSP. Appended to preserve existing GS offsets.
    pub syscall_user_rsp: AtomicU64,
    /// AddressSpace object currently active on this CPU (zero for kernel-only context).
    pub active_space: AtomicUsize,
    /// Process selector currently active on this CPU (zero for kernel/idle).
    pub active_process: AtomicU8,
    /// PID paired with active_process; zero for kernel/idle.
    pub active_pid: AtomicU64,
}

const _: () = assert!(core::mem::offset_of!(CpuLocal, kernel_stack_top) == 16);
const _: () = assert!(core::mem::offset_of!(CpuLocal, syscall_user_rsp) == 200);
#[cfg(any(euk_d6, euk_g4, euk_g5))]
const _: () = assert!(
    core::mem::offset_of!(CpuLocal, kernel_stack_top) == crate::usermode::SYSCALL_KERNEL_RSP_OFFSET
);
#[cfg(any(euk_d6, euk_g4, euk_g5))]
const _: () = assert!(
    core::mem::offset_of!(CpuLocal, syscall_user_rsp) == crate::usermode::SYSCALL_USER_RSP_OFFSET
);

impl Default for CpuLocal {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuLocal {
    pub const fn new() -> Self {
        Self {
            self_ptr: AtomicUsize::new(0),
            cpu_id: AtomicU32::new(0),
            apic_id: AtomicU32::new(0),
            kernel_stack_top: AtomicU64::new(0),
            current_thread: AtomicU64::new(0),
            preempt_count: AtomicU32::new(0),
            irq_depth: AtomicU32::new(0),
            need_resched: AtomicBool::new(false),
            state: AtomicU8::new(CpuState::Offline as u8),
            timer_ticks: AtomicU64::new(0),
            ipi_handled: [const { AtomicU64::new(0) }; 8],
            ipi_sent: [const { AtomicU64::new(0) }; 8],
            sched_ticks: AtomicU64::new(0),
            active_cr3: AtomicU64::new(0),
            syscall_user_rsp: AtomicU64::new(0),
            active_space: AtomicUsize::new(0),
            active_process: AtomicU8::new(0),
            active_pid: AtomicU64::new(0),
        }
    }

    pub fn id(&self) -> CpuId {
        self.cpu_id.load(Ordering::Acquire)
    }
    pub fn apic(&self) -> u32 {
        self.apic_id.load(Ordering::Acquire)
    }
    pub fn state(&self) -> CpuState {
        CpuState::from_u8(self.state.load(Ordering::Acquire))
    }
    /// Atomic state transition; false if the current state was not `from`.
    pub fn transition(&self, from: CpuState, to: CpuState) -> bool {
        self.state
            .compare_exchange(from as u8, to as u8, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    pub fn is_online(&self) -> bool {
        self.state() == CpuState::Online
    }
    /// CR3 root currently published for this CPU.
    pub fn active_cr3(&self) -> u64 {
        self.active_cr3.load(Ordering::Acquire)
    }
    /// Publish the root after a successful local CR3 transition.
    pub fn set_active_cr3(&self, cr3: u64) {
        self.active_cr3.store(cr3, Ordering::Release);
    }
    /// Kernel stack selected for this CPU's next ring-3 privilege transition.
    pub fn kernel_stack_top(&self) -> u64 {
        self.kernel_stack_top.load(Ordering::Acquire)
    }
    pub fn active_space(&self) -> usize {
        self.active_space.load(Ordering::Acquire)
    }
    pub fn set_active_space(&self, address: usize) {
        self.active_space.store(address, Ordering::Release);
    }
    pub fn active_process(&self) -> u8 {
        self.active_process.load(Ordering::Acquire)
    }
    pub fn active_pid(&self) -> u64 {
        self.active_pid.load(Ordering::Acquire)
    }
    pub fn set_active_process(&self, process: u8, pid: u64) {
        self.active_pid.store(pid, Ordering::Release);
        self.active_process.store(process, Ordering::Release);
    }
}

/// Updates the calling CPU's privilege-transition stack in both GS-visible state and its TSS.
/// The BSP uses the boot GDT/TSS; APs use the TSS prepared and loaded for their own slot.
pub fn set_current_kernel_stack(top: u64) -> Result<(), SmpError> {
    #[cfg(not(test))]
    let irq_was_enabled = super::preempt::irq_save();
    let result = (|| {
        if top == 0 || top % 16 != 0 {
            return Err(SmpError::InvalidState);
        }
        let local = current();
        let id = local.id();
        let slot_address = local as *const CpuLocal as usize;
        if local.self_ptr.load(Ordering::Acquire) != slot_address || id as usize >= MAX_CPUS {
            return Err(SmpError::InvalidState);
        }
        #[cfg(all(target_arch = "x86_64", not(test)))]
        {
            if id == 0 {
                crate::stacks::set_bsp_kernel_stack(top).map_err(|_| SmpError::Hardware)?;
            } else {
                hw::set_kernel_stack(id, top)?;
            }
        }
        local.kernel_stack_top.store(top, Ordering::Release);
        Ok(())
    })();
    #[cfg(not(test))]
    super::preempt::irq_restore(irq_was_enabled);
    result
}

// --- slot table ------------------------------------------------------------------------------

#[cfg(not(test))]
static CPUS: [CpuLocal; MAX_CPUS] = [const { CpuLocal::new() }; MAX_CPUS];

#[cfg(not(test))]
fn table() -> &'static [CpuLocal; MAX_CPUS] {
    &CPUS
}

// Host tests: each test thread gets a private "machine" (its own slot table) unless it adopts
// another thread's, so tests cannot interfere and multi-thread tests can share one on purpose.
#[cfg(test)]
std::thread_local! {
    static SIM_WORLD: core::cell::Cell<Option<&'static [CpuLocal; MAX_CPUS]>> =
        const { core::cell::Cell::new(None) };
    static SIM_ID: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}
#[cfg(test)]
pub fn sim_world() -> &'static [CpuLocal; MAX_CPUS] {
    SIM_WORLD.with(|w| match w.get() {
        Some(t) => t,
        None => {
            let t: &'static [CpuLocal; MAX_CPUS] =
                Box::leak(Box::new([const { CpuLocal::new() }; MAX_CPUS]));
            w.set(Some(t));
            t
        }
    })
}
/// Makes the calling thread behave as CPU `id` of `world`.
#[cfg(test)]
pub fn sim_adopt(world: &'static [CpuLocal; MAX_CPUS], id: u32) {
    SIM_WORLD.with(|w| w.set(Some(world)));
    SIM_ID.with(|c| c.set(id));
}
#[cfg(test)]
pub fn sim_set_cpu(id: u32) {
    SIM_ID.with(|c| c.set(id));
}
#[cfg(test)]
fn table() -> &'static [CpuLocal; MAX_CPUS] {
    sim_world()
}

/// Slot of CPU `id`, whatever CPU asks.
pub fn cpu(id: CpuId) -> Option<&'static CpuLocal> {
    table().get(id as usize)
}

static GS_READY: AtomicBool = AtomicBool::new(false);

/// The calling CPU's slot.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn current() -> &'static CpuLocal {
    if !GS_READY.load(Ordering::Acquire) {
        return &table()[0];
    }
    let p: usize;
    // SAFETY: GS_READY is set only after IA32_GS_BASE was pointed at a slot whose first field is
    // its own address, on the CPU that is executing this (each CPU installs its own GS base
    // before running any code that calls `current`).
    unsafe {
        core::arch::asm!("mov {}, gs:[0]", out(reg) p,
            options(nostack, preserves_flags, readonly));
        &*(p as *const CpuLocal)
    }
}
#[cfg(test)]
pub fn current() -> &'static CpuLocal {
    &sim_world()[SIM_ID.with(|c| c.get()) as usize]
}
#[cfg(all(not(test), not(target_arch = "x86_64")))]
pub fn current() -> &'static CpuLocal {
    &table()[0]
}

pub fn current_id() -> CpuId {
    current().id()
}

/// Initialises slot `id`. Called by the BSP before the CPU runs (and for the BSP itself).
pub fn init_slot(id: CpuId, apic_id: u32, stack_top: u64) -> Result<(), SmpError> {
    let s = cpu(id).ok_or(SmpError::BadCpu)?;
    if stack_top % 16 != 0 {
        return Err(SmpError::InvalidState);
    }
    // Reject a second CPU with the same APIC id: it would receive the first one's IPIs.
    for other in table().iter() {
        if other.id() != id
            && other.state() != CpuState::Offline
            && other.apic() == apic_id
            && other.self_ptr.load(Ordering::Acquire) != 0
        {
            return Err(SmpError::InvalidState);
        }
    }
    s.self_ptr
        .store(s as *const CpuLocal as usize, Ordering::Release);
    s.cpu_id.store(id, Ordering::Release);
    s.apic_id.store(apic_id, Ordering::Release);
    s.kernel_stack_top.store(stack_top, Ordering::Release);
    s.current_thread.store(0, Ordering::Release);
    s.preempt_count.store(0, Ordering::Release);
    s.irq_depth.store(0, Ordering::Release);
    s.need_resched.store(false, Ordering::Release);
    s.timer_ticks.store(0, Ordering::Release);
    for counter in &s.ipi_handled {
        counter.store(0, Ordering::Release);
    }
    for counter in &s.ipi_sent {
        counter.store(0, Ordering::Release);
    }
    s.sched_ticks.store(0, Ordering::Release);
    s.syscall_user_rsp.store(0, Ordering::Release);
    s.set_active_space(0);
    s.set_active_process(0, 0);
    s.set_active_cr3(0);
    Ok(())
}

/// Finds the CPU whose local APIC id is `apic_id`.
pub fn find_by_apic(apic_id: u32) -> Option<&'static CpuLocal> {
    table().iter().find(|s| {
        s.self_ptr.load(Ordering::Acquire) != 0
            && s.state() != CpuState::Offline
            && s.apic() == apic_id
    })
}

/// Number of CPUs currently `Online`.
pub fn online_count() -> u32 {
    table().iter().filter(|s| s.is_online()).count() as u32
}

/// Bit mask of online CPU ids.
pub fn online_mask() -> u64 {
    let mut m = 0;
    for (i, s) in table().iter().enumerate() {
        if s.is_online() {
            m |= 1u64 << i;
        }
    }
    m
}

// --- per-CPU descriptors (hardware) -------------------------------------------------------

#[cfg(target_arch = "x86_64")]
mod hw {
    use super::*;
    use crate::gdt::{Gdt, KERNEL_CODE, KERNEL_DATA, TSS_SELECTOR, Tss};
    use crate::stacks::{self, StackSet};
    use core::mem::MaybeUninit;

    #[repr(C, align(16))]
    struct CpuTss(Tss);
    #[repr(C, align(16))]
    struct BootStack([u8; AP_STACK_SIZE]);

    // Zero-initialised (BSS) statics. A slot is written by the BSP before its CPU starts, and
    // afterwards only the hardware of that CPU reads it (GDT/TSS) or that CPU's own code runs
    // on it (stacks). `ltr` sets the TSS busy bit in the GDT, hence the writable memory.
    static mut STACKS: [StackSet; MAX_CPUS] = [const { StackSet::new() }; MAX_CPUS];
    static mut BOOT_STACKS: [BootStack; MAX_CPUS] =
        [const { BootStack([0; AP_STACK_SIZE]) }; MAX_CPUS];
    static mut TSS: [CpuTss; MAX_CPUS] = [const { CpuTss(Tss::new()) }; MAX_CPUS];
    static mut GDT: [MaybeUninit<Gdt>; MAX_CPUS] = [const { MaybeUninit::uninit() }; MAX_CPUS];
    static PREPARED: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];

    static IDT_LIMIT: AtomicU32 = AtomicU32::new(0);
    static IDT_BASE: AtomicU64 = AtomicU64::new(0);

    #[repr(C, packed)]
    struct Pseudo {
        limit: u16,
        base: u64,
    }

    /// Records the BSP's loaded IDT so APs can load the same table.
    ///
    /// # Safety
    /// Ring 0, after `traps::init_bsp`.
    pub unsafe fn capture_bsp_idt() -> Result<(), SmpError> {
        let mut p = Pseudo { limit: 0, base: 0 };
        // SAFETY: sidt writes 10 bytes into `p`.
        unsafe {
            core::arch::asm!("sidt [{}]", in(reg) &mut p as *mut Pseudo, options(nostack, preserves_flags))
        };
        let (limit, base) = (p.limit, p.base);
        if base == 0 || limit < 256 * 16 - 1 {
            return Err(SmpError::Hardware);
        }
        IDT_BASE.store(base, Ordering::Release);
        IDT_LIMIT.store(limit as u32, Ordering::Release);
        Ok(())
    }

    /// Builds AP `id`'s stacks, TSS and GDT (pure memory work). Returns the boot stack top.
    pub fn prepare_ap(id: CpuId, apic_id: u32, map_limit: u64) -> Result<u64, SmpError> {
        let i = id as usize;
        if i == 0 || i >= MAX_CPUS {
            return Err(SmpError::BadCpu);
        }
        if PREPARED[i].swap(true, Ordering::AcqRel) {
            return Err(SmpError::InvalidState);
        }
        // SAFETY: PREPARED[i] was false, so no other code holds references into slot i; the
        // slot's CPU has not started.
        let r = unsafe {
            let stacks = &*(&raw const STACKS[i]);
            let tss = &mut *(&raw mut TSS[i]);
            let tss_base = &raw const TSS[i] as u64;
            stacks::prepare(stacks, &mut tss.0, tss_base, map_limit).map(|g| {
                (*(&raw mut GDT[i])).write(g);
            })
        };
        if r.is_err() {
            PREPARED[i].store(false, Ordering::Release);
            return Err(SmpError::Hardware);
        }
        // SAFETY: address-of only.
        let top = unsafe { &raw const BOOT_STACKS[i] } as u64 + AP_STACK_SIZE as u64;
        if let Err(error) = init_slot(id, apic_id, top) {
            PREPARED[i].store(false, Ordering::Release);
            return Err(error);
        }
        Ok(top)
    }

    /// Releases the AP's old GDT/TSS preparation after a confirmed stop. The AP must
    /// already be in Starting (the BSP won Stopped -> Starting) and have no live context.
    pub fn reset_prepared_ap(id: CpuId) -> Result<(), SmpError> {
        let i = id as usize;
        if i == 0 || i >= MAX_CPUS {
            return Err(SmpError::BadCpu);
        }
        let slot = cpu(id).ok_or(SmpError::BadCpu)?;
        if slot.state() != CpuState::Starting
            || slot.current_thread.load(Ordering::Acquire) != 0
            || slot.irq_depth.load(Ordering::Acquire) != 0
            || slot.preempt_count.load(Ordering::Acquire) != 0
            || slot.active_space() != 0
            || slot.active_process() != 0
            || slot.active_pid() != 0
        {
            return Err(SmpError::InvalidState);
        }
        PREPARED[i].store(false, Ordering::Release);
        Ok(())
    }

    /// Updates the already-loaded TSS.RSP0 for the calling AP. The slot is CPU-owned after
    /// `load_this_cpu`; callers must execute on that AP with interrupts disabled.
    pub(super) fn set_kernel_stack(id: CpuId, top: u64) -> Result<(), SmpError> {
        let i = id as usize;
        if i == 0
            || i >= MAX_CPUS
            || !PREPARED[i].load(Ordering::Acquire)
            || !cpu(id).is_some_and(|slot| slot.is_online())
            || top == 0
            || top % 16 != 0
        {
            return Err(SmpError::InvalidState);
        }
        // SAFETY: called only by the owning online AP with local interrupts disabled. Its TSS
        // was fully prepared before startup and is not accessed by another CPU.
        let tss = unsafe { &mut *(&raw mut TSS[i]) };
        tss.0.set_rsp0(top).map_err(|_| SmpError::Hardware)
    }

    /// Loads this AP's GDT, TSS and the shared IDT, then points GS at its slot.
    ///
    /// # Safety
    /// Ring 0, interrupts disabled, called once on the CPU being started, after `prepare_ap(id)`
    /// and after the BSP captured the IDT. Page tables must map the GDT/TSS/IDT/handlers.
    pub unsafe fn load_this_cpu(id: CpuId) -> Result<(), SmpError> {
        let i = id as usize;
        if i == 0 || i >= MAX_CPUS || !PREPARED[i].load(Ordering::Acquire) {
            return Err(SmpError::InvalidState);
        }
        let idt_base = IDT_BASE.load(Ordering::Acquire);
        if idt_base == 0 {
            return Err(SmpError::InvalidState);
        }
        // SAFETY: slot i was initialised by prepare_ap; it is exclusively this CPU's now.
        let gdtr = unsafe { (*(&raw const GDT[i])).assume_init_ref().pointer() };
        let idtr = Pseudo {
            limit: IDT_LIMIT.load(Ordering::Acquire) as u16,
            base: idt_base,
        };
        // SAFETY: gdtr/idtr describe static tables that outlive the CPU; the TSS is fresh (not
        // busy); the far return reloads CS with the kernel code selector.
        unsafe {
            core::arch::asm!(
                "lgdt [{gdtr}]",
                "push {cs}",
                "lea {tmp}, [2f + rip]",
                "push {tmp}",
                "retfq",
                "2:",
                "mov ds, {data:x}",
                "mov es, {data:x}",
                "mov ss, {data:x}",
                "mov fs, {zero:x}",
                "mov gs, {zero:x}",
                "ltr {tr:x}",
                "lidt [{idtr}]",
                gdtr = in(reg) &gdtr as *const _,
                idtr = in(reg) &idtr as *const Pseudo,
                cs = in(reg) u64::from(KERNEL_CODE),
                data = in(reg) u32::from(KERNEL_DATA),
                zero = in(reg) 0u32,
                tr = in(reg) u32::from(TSS_SELECTOR),
                tmp = out(reg) _,
                options(preserves_flags),
            );
        }
        install_gs(id)
    }
}

#[cfg(target_arch = "x86_64")]
pub use hw::{capture_bsp_idt, load_this_cpu, prepare_ap, reset_prepared_ap};

/// Points `IA32_GS_BASE` at slot `id` on the calling CPU.
#[cfg(all(target_arch = "x86_64", not(test)))]
pub fn install_gs(id: CpuId) -> Result<(), SmpError> {
    let s = cpu(id).ok_or(SmpError::BadCpu)?;
    let addr = s.self_ptr.load(Ordering::Acquire);
    if addr != s as *const CpuLocal as usize {
        return Err(SmpError::InvalidState);
    }
    // SAFETY: ring 0; the MSR exists on every x86-64 CPU; the value is a canonical kernel address.
    unsafe {
        core::arch::asm!("wrmsr", in("ecx") GS_BASE_MSR, in("eax") addr as u32,
            in("edx") (addr >> 32) as u32, options(nomem, nostack, preserves_flags));
    }
    GS_READY.store(true, Ordering::Release);
    Ok(())
}
#[cfg(test)]
pub fn install_gs(id: CpuId) -> Result<(), SmpError> {
    cpu(id).ok_or(SmpError::BadCpu)?;
    sim_set_cpu(id);
    GS_READY.store(true, Ordering::Release);
    Ok(())
}

pub fn gs_ready() -> bool {
    GS_READY.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_what_the_asm_expects() {
        assert_eq!(core::mem::offset_of!(CpuLocal, self_ptr), OFF_SELF);
        assert_eq!(core::mem::offset_of!(CpuLocal, kernel_stack_top), 16);
        assert_eq!(core::mem::offset_of!(CpuLocal, syscall_user_rsp), 200);
        assert_eq!(core::mem::align_of::<CpuLocal>(), 64);
        assert_eq!(core::mem::size_of::<CpuLocal>() % 64, 0);
    }

    #[test]
    fn syscall_stack_and_scratch_are_cpu_local() {
        let world = sim_world();
        sim_adopt(world, 0);
        init_slot(0, 0, 0x1000).unwrap();
        assert_eq!(set_current_kernel_stack(0), Err(SmpError::InvalidState));
        set_current_kernel_stack(0x8000).unwrap();
        current().syscall_user_rsp.store(0x1234, Ordering::Release);
        current().set_active_space(0xAAAA);
        current().set_active_process(1, 101);
        current().need_resched.store(true, Ordering::Release);
        sim_set_cpu(1);
        init_slot(1, 1, 0x2000).unwrap();
        set_current_kernel_stack(0x9000).unwrap();
        current().syscall_user_rsp.store(0x5678, Ordering::Release);
        current().set_active_space(0xBBBB);
        current().set_active_process(2, 202);
        current().need_resched.store(false, Ordering::Release);
        assert_eq!(current().kernel_stack_top(), 0x9000);
        assert_eq!(current().syscall_user_rsp.load(Ordering::Acquire), 0x5678);
        assert_eq!(current().active_space(), 0xBBBB);
        assert_eq!(current().active_process(), 2);
        assert_eq!(current().active_pid(), 202);
        assert!(!current().need_resched.load(Ordering::Acquire));
        sim_set_cpu(0);
        assert_eq!(current().kernel_stack_top(), 0x8000);
        assert_eq!(current().syscall_user_rsp.load(Ordering::Acquire), 0x1234);
        assert_eq!(current().active_space(), 0xAAAA);
        assert_eq!(current().active_process(), 1);
        assert_eq!(current().active_pid(), 101);
        assert!(current().need_resched.load(Ordering::Acquire));
    }

    #[test]
    fn active_address_space_roots_are_cpu_local() {
        let world = sim_world();
        init_slot(0, 0, 0x1000).unwrap();
        init_slot(1, 5, 0x2000).unwrap();
        world[0].set_active_cr3(0x4000);
        world[1].set_active_cr3(0x8000);
        assert_eq!(world[0].active_cr3(), 0x4000);
        assert_eq!(world[1].active_cr3(), 0x8000);
        world[1].set_active_cr3(0);
        assert_eq!(world[1].active_cr3(), 0);
        assert_eq!(world[0].active_cr3(), 0x4000);
    }

    #[test]
    fn slots_are_independent() {
        let w = sim_world();
        init_slot(0, 0, 0x1000).unwrap();
        init_slot(1, 5, 0x2000).unwrap();
        w[0].current_thread.store(7, Ordering::SeqCst);
        w[1].current_thread.store(9, Ordering::SeqCst);
        sim_set_cpu(0);
        assert_eq!(current().current_thread.load(Ordering::SeqCst), 7);
        sim_set_cpu(1);
        assert_eq!(current().current_thread.load(Ordering::SeqCst), 9);
        assert_eq!(current_id(), 1);
        assert_eq!(current().apic(), 5);
        assert_eq!(current().kernel_stack_top.load(Ordering::SeqCst), 0x2000);
        assert_eq!(
            current().self_ptr.load(Ordering::SeqCst),
            &w[1] as *const _ as usize
        );
    }

    #[test]
    fn init_slot_validation() {
        let _ = sim_world();
        assert_eq!(init_slot(MAX_CPUS as u32, 1, 0x1000), Err(SmpError::BadCpu));
        assert_eq!(
            init_slot(0, 0, 0x1008),
            Err(SmpError::InvalidState),
            "unaligned stack"
        );
        init_slot(0, 3, 0x1000).unwrap();
        cpu(0)
            .unwrap()
            .state
            .store(CpuState::Online as u8, Ordering::SeqCst);
        assert_eq!(
            init_slot(1, 3, 0x2000),
            Err(SmpError::InvalidState),
            "duplicate APIC id"
        );
        init_slot(1, 4, 0x2000).unwrap();
    }

    #[test]
    fn state_machine_is_atomic() {
        let _ = sim_world();
        let s = cpu(2).unwrap();
        assert_eq!(s.state(), CpuState::Offline);
        assert!(s.transition(CpuState::Offline, CpuState::Starting));
        assert!(!s.transition(CpuState::Offline, CpuState::Starting));
        assert!(s.transition(CpuState::Starting, CpuState::Online));
        assert!(
            !s.transition(CpuState::Starting, CpuState::Failed),
            "late failure loses the race"
        );
        assert!(s.is_online());
    }

    #[test]
    fn online_accounting_and_lookup() {
        let w = sim_world();
        init_slot(0, 10, 0x1000).unwrap();
        init_slot(3, 13, 0x2000).unwrap();
        w[0].state.store(CpuState::Online as u8, Ordering::SeqCst);
        w[3].state.store(CpuState::Online as u8, Ordering::SeqCst);
        assert_eq!(online_count(), 2);
        assert_eq!(online_mask(), 0b1001);
        assert_eq!(find_by_apic(13).unwrap().id(), 3);
        assert!(find_by_apic(99).is_none());
    }
}
