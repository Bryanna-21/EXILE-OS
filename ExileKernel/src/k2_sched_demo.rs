//! K2-SCHED hardware-timer integration test.
//! The IRQ handler only accounts a tick and requests rescheduling. Actual context
//! switches occur at explicit thread-context preemption points after the IRQ returns.
use super::*;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use crate::dispatch::CpuHooks;
use crate::timer::TimerSource;

const MAX_SPINS: u64 = 250_000_000;
const PREEMPT_MASK: u64 = 0x3fff;

static RESCHED: AtomicBool = AtomicBool::new(false);
static A_PROGRESS: AtomicU64 = AtomicU64::new(0);
static B_PROGRESS: AtomicU64 = AtomicU64::new(0);
static A_RESUMED: AtomicBool = AtomicBool::new(false);
static PREEMPTIONS: AtomicU64 = AtomicU64::new(0);

fn cpu_id() -> usize {
    0
}

fn irq_save() -> bool {
    crate::smp::preempt::irq_save()
}

fn irq_restore(was_enabled: bool) {
    crate::smp::preempt::irq_restore(was_enabled);
}

fn preempt_disable() {
    if crate::smp::preempt::disable().is_err() {
        fail("K2 preempt-disable overflow");
    }
}

fn preempt_enable() {
    match crate::smp::preempt::enable() {
        Ok(true) => RESCHED.store(true, Ordering::Release),
        Ok(false) => {}
        Err(_) => fail("K2 preempt-enable underflow"),
    }
}

// The K2 scheduler test explicitly exercises XMM0 isolation. The production switch
// therefore saves/restores the complete legacy x87/SSE image for each thread.
unsafe fn fpu_init(area: *mut u8) {
    let mxcsr: u32 = 0x1f80;
    // SAFETY: each area is a 64-byte-aligned, 1024-byte FpuArea owned by one thread.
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

unsafe fn fpu_switch(previous: *mut u8, next: *const u8) {
    // SAFETY: dispatch calls this with IF=0 and stable per-thread FpuArea pointers.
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

fn set_resched() {
    RESCHED.store(true, Ordering::Release);
}

fn take_resched() -> bool {
    RESCHED.swap(false, Ordering::AcqRel)
}

fn kick_cpu(_cpu: usize) {
    // K2-SCHED is a single-BSP test. Remote reschedule IPIs belong to K4-SMP.
}

static CPU_HOOKS: CpuHooks = CpuHooks {
    cpu_id,
    irq_save,
    irq_restore,
    preempt_disable,
    preempt_enable,
    fpu_init,
    fpu_switch,
    set_resched,
    take_resched,
    kick_cpu,
};

extern "sysv64" fn first_run() {
    ok(KERNEL.with(|kernel| kernel.complete_switch()), "K2 complete switch");
    // New threads inherit IF=0 from the switch trampoline. The IDT, PIC and timer
    // handler have all been installed before the first dispatch.
    unsafe { crate::irq::enable_interrupts() };
}

extern "sysv64" fn exit_hook(status: i32) -> ! {
    super::exit_hook(status)
}

fn load_xmm0(value: &[u8; 16]) {
    // SAFETY: XMM0 is caller-clobbered by the SysV ABI; this is the deliberate
    // per-thread test payload whose value must survive a scheduler context switch.
    unsafe {
        core::arch::asm!(
            "movdqu xmm0, [{value}]",
            value = in(reg) value.as_ptr(),
            options(nostack, preserves_flags)
        );
    }
}

fn store_xmm0(value: &mut [u8; 16]) {
    // SAFETY: the output buffer is exactly 16 writable bytes.
    unsafe {
        core::arch::asm!(
            "movdqu [{value}], xmm0",
            value = in(reg) value.as_mut_ptr(),
            options(nostack, preserves_flags)
        );
    }
}

fn require_xmm0(expected: &[u8; 16], label: &str) {
    let mut actual = [0u8; 16];
    store_xmm0(&mut actual);
    if &actual != expected {
        fail(label);
    }
}

fn tick_handler(_vector: u8, _cookie: usize) -> crate::irq::HandlerResult {
    crate::timer::CLOCK.tick();
    // Bookkeeping only. No context switch is permitted inside interrupt dispatch.
    let _ = dispatch::tick(&KERNEL);
    crate::irq::HandlerResult::Handled
}

extern "sysv64" fn worker_a(_: u64) -> i32 {
    const PATTERN: [u8; 16] = [0xA5; 16];
    load_xmm0(&PATTERN);

    for iteration in 0..MAX_SPINS {
        if B_PROGRESS.load(Ordering::Acquire) != 0 {
            break;
        }
        if iteration & PREEMPT_MASK == 0 {
            A_PROGRESS.fetch_add(1, Ordering::Relaxed);
            // This point executes in thread context, after any timer IRQ has EOI'd.
            if unsafe { dispatch::preempt_point_irqsafe(&KERNEL) }
                .unwrap_or_else(|_| fail("K2 worker A preemption point"))
            {
                PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    if B_PROGRESS.load(Ordering::Acquire) == 0 {
        fail("K2 timer did not preempt worker A");
    }
    require_xmm0(&PATTERN, "K2 worker A FPU state corrupted");
    A_RESUMED.store(true, Ordering::Release);
    0
}

extern "sysv64" fn worker_b(_: u64) -> i32 {
    const PATTERN: [u8; 16] = [0x5A; 16];
    load_xmm0(&PATTERN);
    B_PROGRESS.store(1, Ordering::Release);

    for iteration in 0..MAX_SPINS {
        if A_RESUMED.load(Ordering::Acquire) {
            break;
        }
        if iteration & PREEMPT_MASK == 0
            && unsafe { dispatch::preempt_point_irqsafe(&KERNEL) }
                .unwrap_or_else(|_| fail("K2 worker B preemption point"))
        {
            PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
        }
    }

    if !A_RESUMED.load(Ordering::Acquire) {
        fail("K2 timer did not resume worker A");
    }
    require_xmm0(&PATTERN, "K2 worker B FPU state corrupted");
    0
}

extern "sysv64" fn idle(_: u64) -> i32 {
    loop {
        let (live, stacks, created, destroyed, switches, consistent) = KERNEL.with(|kernel| {
            kernel.reap_terminated(|id, status| {
                serial("EUK K2 SCHED reaped id=");
                serial_u64(id.0);
                serial(" status=");
                serial_u64(status as u64);
                serial("\n");
            });
            (
                kernel.sched().live_threads(),
                kernel.stacks().stacks_in_use(),
                kernel.stacks().created_total(),
                kernel.stacks().destroyed_total(),
                kernel.switch_count(),
                kernel.check_accounting().is_ok() && kernel.sched().check_invariants().is_ok(),
            )
        });

        if live == 1 {
            // Quiesce in the safe order: mask source, stop timer, unregister handler,
            // then leave interrupts disabled before the emulator exit.
            unsafe { crate::irq::disable_interrupts() };
            crate::with_pic(|pic| pic.mask_irq(0)).unwrap_or_else(|_| fail("K2 mask PIT IRQ"));
            let mut pit = crate::pit::Pit::new(unsafe { crate::pic::HwPorts::new() });
            pit.stop();
            crate::timer::uninstall(&crate::irq::IRQS, crate::irq::LEGACY_BASE)
                .unwrap_or_else(|_| fail("K2 timer uninstall"));

            let ticks = crate::timer::CLOCK.ticks();
            let preemptions = PREEMPTIONS.load(Ordering::Acquire);
            if !consistent
                || stacks != 1
                || created != destroyed + 1
                || ticks == 0
                || preemptions < 2
                || A_PROGRESS.load(Ordering::Acquire) == 0
                || B_PROGRESS.load(Ordering::Acquire) == 0
            {
                fail("K2 scheduler accounting or preemption invariant");
            }
            serial("EUK K2 SCHED ticks=");
            serial_u64(ticks);
            serial(" preemptions=");
            serial_u64(preemptions);
            serial(" context_switches=");
            serial_u64(switches);
            serial("\nEUK K2 SCHEDULER_OK\n");
            finish(true);
        }

        // Idle is a normal thread-context scheduling point; timer ticks only request reschedule.
        if unsafe { dispatch::preempt_point_irqsafe(&KERNEL) }
            .unwrap_or_else(|_| fail("K2 idle preemption point"))
        {
            PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
        }
        ok(unsafe { dispatch::yield_now(&KERNEL) }, "K2 idle yield");
    }
}

pub fn run() -> ! {
    if !dispatch::install_hooks(&CPU_HOOKS) {
        fail("K2 CPU hooks already installed");
    }
    switch::install_hooks(first_run, exit_hook);

    let lo = core::ptr::addr_of_mut!(POOL) as usize;
    let hi = lo + POOL_BYTES;
    let pool = ok(
        StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, MAP_LIMIT as u64),
        "K2 stack pool",
    );
    let text_start = core::ptr::addr_of!(super::__text_start) as usize as u64;
    let text_end = core::ptr::addr_of!(super::__text_end) as usize as u64;
    let config = Config {
        text_start,
        text_end,
        trampoline: switch::trampoline_address(),
    };
    KERNEL.install(ok(
        Kernel::new(config, pool, RawMem { lo, hi }),
        "K2 scheduler init",
    ));

    let priority = Priority::new(4).unwrap_or_else(|_| fail("K2 priority"));
    KERNEL.with(|kernel| {
        ok(kernel.create_idle(entry(idle), 0), "K2 create idle");
        ok(
            kernel.create(ThreadParams { entry: entry(worker_a), arg: 0, priority }),
            "K2 create worker A",
        );
        ok(
            kernel.create(ThreadParams { entry: entry(worker_b), arg: 0, priority }),
            "K2 create worker B",
        );
    });

    let mut pit = crate::pit::Pit::new(unsafe { crate::pic::HwPorts::new() });
    let rate = pit.start_periodic(100).unwrap_or_else(|_| fail("K2 PIT start"));
    crate::timer::CLOCK.configure(rate).unwrap_or_else(|_| fail("K2 clock configure"));
    crate::timer::CLOCK.reset();
    RESCHED.store(false, Ordering::Release);
    A_PROGRESS.store(0, Ordering::Release);
    B_PROGRESS.store(0, Ordering::Release);
    A_RESUMED.store(false, Ordering::Release);
    PREEMPTIONS.store(0, Ordering::Release);

    crate::irq::IRQS
        .register(crate::irq::LEGACY_BASE, crate::irq::OWNER_TIMER, tick_handler, 0)
        .unwrap_or_else(|_| fail("K2 timer handler registration"));
    crate::with_pic(|pic| pic.unmask_irq(0)).unwrap_or_else(|_| fail("K2 unmask PIT IRQ"));

    serial("EUK K2 SCHED: PIT preemption test started\n");
    // The bootstrap stack is never resumed; all worker scheduling begins with IF=0.
    let _ = unsafe { dispatch::reschedule(&KERNEL) };
    fail("K2 scheduler bootstrap context resumed")
}
