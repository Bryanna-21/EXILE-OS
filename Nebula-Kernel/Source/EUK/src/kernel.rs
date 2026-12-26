#![no_std]
#![no_main]
mod boot_foundation;
mod bootinfo;
mod cpu;
mod frame;
mod gdt;
mod idt;
mod memory;
#[cfg(any(euk_uefi, test))]
#[allow(dead_code)]
mod uefi_boot;

// E3 virtual-memory foundation and its shared primitives.
#[allow(dead_code)]
mod e3;
// F4 address-space layer: compiled in, never called from the boot path.
mod e4;
#[allow(dead_code)]
mod frame_alloc;
#[allow(dead_code)]
mod h2;
pub(crate) use h2::nebula_memory_contract;
#[path = "../../../Core/Interrupts/src/lib.rs"]
pub(crate) mod nebula_interrupt_contract;
// H3 reclamation manager is compiled but never invoked by the boot path.
#[allow(dead_code)]
mod h3;
// Phase 1 VM runtime composition is opt-in and never called from the default boot path.
#[cfg(euk_vm_runtime)]
#[allow(dead_code)]
mod runtime;
// H4 teardown integration is opt-in and never invoked by the default boot path.
#[cfg(euk_h4)]
#[allow(dead_code)]
mod h4;
// H5 pressure coordination is opt-in and explicitly driven; never boot-invoked.
#[cfg(euk_h5)]
#[allow(dead_code)]
mod h5;
// K5 security/recovery contracts are opt-in; no platform backend or boot activation is claimed.
#[cfg(euk_k5)]
#[allow(dead_code)]
mod k5;
// K4 device/driver boundary adapters are opt-in and never start hardware or drivers at boot.
#[cfg(euk_k4)]
#[allow(dead_code)]
mod k4;
#[cfg(euk_high_half)]
#[allow(dead_code)]
mod u2;
// U3: guarded kernel stacks over the live U2 address space; opt-in only.
#[cfg(euk_u3)]
#[allow(dead_code)]
mod u3;
// U4: high-half trap and fault readiness; opt-in only.
#[allow(dead_code)]
mod heap;
#[allow(dead_code)]
mod heap_backing;
#[allow(dead_code)]
mod page_perms;
#[cfg(euk_u4)]
#[allow(dead_code)]
mod u4;
#[allow(dead_code)]
mod virt_addr;
// Mission F3: opt-in hardware-backed inactive address-space self-test (cfg euk_vm_selftest).
#[cfg(euk_vm_selftest)]
mod vm_selftest;

// Mission A2: early physical-memory allocator and reservation contracts.
#[allow(dead_code)]
mod early_alloc;
mod memmap_norm;
#[allow(dead_code)]
mod phys_handoff;
mod range;
mod reserve;
mod stacks;
mod traps;
// Mission C3: interrupt controllers, ACPI discovery and timers. Declared so the image
// compiles and links them; they only RUN under the `euk_irq` cfg (build.py --irq), see
// `irq_selftest`. The default boot path is unchanged and never enables interrupts.
#[allow(dead_code)]
mod acpi;
#[allow(dead_code)]
mod apic;
#[allow(dead_code)]
mod hpet;
#[allow(dead_code)]
mod ioapic;
#[allow(dead_code)]
mod irq;
#[cfg(euk_k2_trap)]
mod k2_ioapic;
#[allow(dead_code)]
mod pic;
#[allow(dead_code)]
mod pit;
#[allow(dead_code)]
mod timer;
// Mission C4 SMP modules are compiled but remain opt-in; the default boot path stays BSP-only.
#[allow(dead_code)]
mod smp;
// Mission D3. Declared so the kernel image contains and links the real
// scheduler, stack manager and context-switch assembly; they only RUN under the
// `euk_d3_demo` cfg (see d3_demo.rs). The normal boot path is unchanged.
#[allow(dead_code)]
#[path = "arch/x86_64/context.rs"]
mod context;
#[cfg(euk_d3_demo)]
mod d3_demo;
#[allow(dead_code)]
mod dispatch;
#[cfg(euk_host_mem)]
mod hostmem;
#[allow(dead_code)]
mod kstack;
#[allow(dead_code)]
mod kthread;
#[allow(dead_code)]
mod runqueue;
#[allow(dead_code)]
mod sched;
#[allow(dead_code)]
mod spin;
#[allow(dead_code)]
#[path = "arch/x86_64/switch.rs"]
mod switch;
#[allow(dead_code)]
mod thread;

// D6 and its D5 dependencies are compiled only for the explicit --d6 build.
// They are not activated by the normal boot path.
#[cfg(any(euk_d6, euk_g4, euk_g5, euk_high_half))]
#[allow(dead_code)]
#[path = "d5/address_space.rs"]
pub(crate) mod address_space;
#[cfg(any(euk_d6, euk_g4, euk_g5, euk_high_half))]
#[allow(dead_code)]
#[path = "d5/nebula_adapter.rs"]
pub(crate) mod d5_nebula_adapter;
#[cfg(euk_high_half)]
pub(crate) use address_space as d5_address_space;
#[cfg(any(euk_d6, euk_g4, euk_g5))]
#[allow(dead_code)]
#[path = "d5/elf.rs"]
mod elf;
#[cfg(any(euk_d6, euk_g4, euk_g5))]
#[allow(dead_code)]
#[path = "d5/preempt.rs"]
mod preempt;
#[cfg(any(euk_d6, euk_g4, euk_g5))]
#[allow(dead_code)]
#[path = "d5/process.rs"]
mod process;
#[cfg(any(euk_d6, euk_g4, euk_g5))]
#[allow(dead_code)]
#[path = "d5/sync.rs"]
mod sync;
#[cfg(any(euk_d6, euk_g4, euk_g5))]
#[allow(dead_code)]
#[path = "d5/tls.rs"]
mod tls;
#[cfg(any(euk_d6, euk_g4, euk_g5))]
#[allow(dead_code)]
#[path = "d5/usermode.rs"]
mod usermode;
// B3/B4 capability and IPC integration is compiled only with explicit --d6.
#[cfg(euk_d6)]
#[allow(dead_code)]
mod b3;

#[cfg(euk_d6)]
#[allow(dead_code)]
#[path = "d6/mod.rs"]
mod d6;
// G1 native PCI discovery: compiled and run only with --pci.
#[cfg(any(euk_pci, euk_g2))]
#[allow(dead_code)]
#[path = "e2/mod.rs"]
mod e2;
#[cfg(any(euk_pci, euk_g2))]
#[allow(dead_code)]
#[path = "../../../Meta/Exile/platform/src/hal/pci.rs"]
mod hal_pci;
#[cfg(any(euk_pci, euk_g2))]
#[allow(dead_code)]
mod pci;
// G2 resource/DMA foundation: compiled only by the explicit --g2 build.
#[cfg(euk_g2)]
#[allow(dead_code)]
mod dma;
#[cfg(euk_g2)]
#[allow(dead_code)]
#[path = "g2/mod.rs"]
mod g2;
// G4 ELF64 executable loading and process-image handoff; opt-in only.
#[cfg(euk_g4)]
#[allow(dead_code)]
mod g4;
// G3 PCI capability and metadata binding foundations; compiled only by --g3.
#[cfg(euk_g3)]
#[allow(dead_code)]
mod g3;
// I1 device resource management: dormant, compiled only by --i1; the boot path never calls it.
#[cfg(euk_i1)]
#[allow(dead_code)]
mod i1;
// I2 device interrupt management is opt-in and never invoked by the default boot path.
#[cfg(euk_i2)]
#[allow(dead_code)]
mod i2;
// J1 device-bound interrupt resource management; dormant unless --j1 is explicit.
#[cfg(euk_j1)]
#[allow(dead_code)]
mod j1;
// J2 handler lifecycle adapter; opt-in only; no boot-path activation.
#[cfg(euk_j2)]
#[allow(dead_code)]
mod j2;
// J3 interrupt delivery/completion coordinator; dormant unless --j3 is explicit.
#[cfg(euk_j3)]
#[allow(dead_code)]
mod j3;
// J4 routing preparation is opt-in; no controller is programmed and boot never invokes it.
#[cfg(euk_j4)]
#[allow(dead_code)]
mod j4;

use core::arch::asm;
use core::panic::PanicInfo;
use memory::{Region, parse_map};
#[cfg(euk_pci)]
static mut G1_PCI_REGISTRY: e2::device_registry::DeviceRegistry<256> =
    e2::device_registry::DeviceRegistry::new();
#[cfg(euk_pci)]
static mut G1_PCI_INVENTORY: pci::PciInventory<256> = pci::PciInventory::new();

const MAP_LIMIT: usize = 1024 * 1024 * 1024;
unsafe fn out(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}
fn serial(text: &str) {
    for byte in text.bytes() {
        let mut ready = false;
        for _ in 0..100_000 {
            let status: u8;
            unsafe {
                asm!("in al, dx", in("dx") 0x3fdu16, out("al") status, options(nomem, nostack, preserves_flags));
            }
            if status & 0x20 != 0 {
                ready = true;
                break;
            }
        }
        if ready {
            unsafe {
                out(0x3f8, byte);
            }
        }
    }
}
fn finish(success: bool) -> ! {
    #[cfg(test_exit)]
    unsafe {
        asm!("out dx, eax", in("dx") 0xf4u16, in("eax") if success { 0x10u32 } else { 0x11u32 }, options(nomem, nostack));
    }
    let _ = success;
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
fn fail(reason: &str) -> ! {
    serial("EUK FAIL: ");
    serial(reason);
    serial("\n");
    finish(false)
}

// Linker-provided bounds of the loaded kernel image.
unsafe extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

const BOOTSTRAP_PREFIX: u64 = 16 * 1024 * 1024;
const MULTIBOOT_INFO_BYTES: u64 = 116;
type KernelAllocator = early_alloc::EarlyAllocator<64, 16, 64>;

// Persistent owner of physical frames after the early allocator handoff.
static mut PHYSICAL_FRAMES: frame_alloc::FrameAllocator<64, 64> =
    frame_alloc::FrameAllocator::new();

// The heap remains explicit-use only; its backing record owns the frame token.
static mut KERNEL_HEAP: heap::Heap<64, 128> = heap::Heap::new();
#[allow(dead_code)]
static mut KERNEL_HEAP_BACKING: Option<heap_backing::BackingRegion> = None;

#[inline(never)]
fn init_physical_memory(
    info: u64,
    map_address: u64,
    map_length: u64,
    regions: &[Region],
    alloc: &mut KernelAllocator,
) -> Result<(), &'static str> {
    let mut intervals = [memmap_norm::Interval::EMPTY; 256];
    let n = memmap_norm::normalize_regions(regions, &mut intervals)
        .map_err(|_| "memory map normalize")?;
    init_physical_memory_intervals(
        &intervals[..n],
        info,
        MULTIBOOT_INFO_BYTES,
        map_address,
        map_length,
        alloc,
    )
}

/// Reserves the bootstrap prefix, kernel image, boot-information object and memory-map storage,
/// then offers only the remaining usable ranges to the early allocator. Shared by the Multiboot
/// path (which normalizes its own map first) and the UEFI path (which receives the intervals
/// from `boot_foundation::ValidatedBoot`): there is exactly one reservation/allocator setup.
#[inline(never)]
fn init_physical_memory_intervals(
    intervals: &[memmap_norm::Interval],
    info: u64,
    info_bytes: u64,
    map_address: u64,
    map_length: u64,
    alloc: &mut KernelAllocator,
) -> Result<(), &'static str> {
    use reserve::ReserveKind;

    let info_end = info
        .checked_add(info_bytes)
        .filter(|end| *end <= MAP_LIMIT as u64)
        .ok_or("boot info reservation bounds")?;
    let map_end = map_address
        .checked_add(map_length)
        .filter(|end| *end <= MAP_LIMIT as u64)
        .ok_or("memory map reservation bounds")?;

    let mut reservations = reserve::ReservationSet::<16>::new();
    let kernel_start = core::ptr::addr_of!(__kernel_start) as u64;
    let kernel_end = core::ptr::addr_of!(__kernel_end) as u64;

    let mut protect = |start: u64, end: u64, kind: ReserveKind| -> Result<(), &'static str> {
        let range = range::PhysRange::new(start, end).map_err(|_| "reservation range")?;
        reservations
            .add(range, kind)
            .map_err(|_| "reservation capacity")
    };

    protect(0, BOOTSTRAP_PREFIX, ReserveKind::Bootstrap)?;
    protect(kernel_start, kernel_end, ReserveKind::KernelImage)?;
    protect(info, info_end, ReserveKind::BootInfo)?;
    protect(map_address, map_end, ReserveKind::MemoryMap)?;

    #[cfg(fault_a2_nomem)]
    let ceiling = 0u64;
    #[cfg(not(fault_a2_nomem))]
    let ceiling = MAP_LIMIT as u64;

    alloc
        .init(memmap_norm::usable_ranges(intervals), reservations, ceiling)
        .map_err(|_| "early allocator init")
}

// SMP builds route every trap through an assembly wrapper (entry.S) that saves the FPU/SSE state
// around this function, so it is exported under a different name there.
#[cfg(all(euk_traps, not(euk_smp)))]
#[unsafe(no_mangle)]
extern "C" fn euk_trap_dispatch(frame: &mut frame::TrapFrame) {
    trap_dispatch_body(frame)
}

#[cfg(euk_smp)]
#[unsafe(no_mangle)]
extern "C" fn euk_trap_dispatch_inner(frame: &mut frame::TrapFrame) {
    // IPIs, the local-APIC timer/error/spurious vectors and device (MSI) vectors never reach the
    // fatal path.
    if let Some(v) = frame.vector_u8() {
        if smp::ipi::dispatch(v) {
            return;
        }
        if matches!(irq::classify_vector(v), irq::VectorClass::Dynamic) {
            irq::dispatch(&irq::IRQS, &mut smp::local_apic::LapicController, v);
            return;
        }
    }
    trap_dispatch_body(frame)
}

#[cfg(euk_traps)]
fn trap_dispatch_body(frame: &mut frame::TrapFrame) {
    // External interrupts (vector >= 32) go to the IRQ layer once a controller is installed.
    // Exceptions (< 32) and every vector while no controller exists take the unchanged fatal
    // path below. The interrupt gate cleared IF, so this runs uninterrupted.
    #[cfg(euk_irq)]
    if let Some(v) = frame.vector_u8() {
        if irq::is_external_vector(v)
            && CONTROLLER_READY.load(core::sync::atomic::Ordering::Acquire)
        {
            dispatch_irq(v);
            return;
        }
    }

    crate::k3_handle_user_fault!(frame);
    if !traps::enter_trap() {
        fail("nested trap");
    }

    let cr2 = if frame.vector == 14 {
        unsafe { traps::read_cr2() }
    } else {
        0
    };
    let report = unsafe { traps::trap_report() };
    let action = traps::handle(frame, cr2, report);
    serial(report.as_str());
    // U4 adds a diagnosis only after the unchanged C2 fatal report; it never changes the action.
    #[cfg(euk_u4)]
    if matches!(action, traps::Action::Fatal) {
        let cr2_for_u4 = if frame.vector == 8 {
            unsafe { traps::read_cr2() }
        } else {
            cr2
        };
        let diag = unsafe { traps::trap_report() };
        diag.clear();
        if u4::runtime::diagnose_into(
            frame.vector,
            frame.error_code,
            cr2_for_u4,
            frame.rip,
            frame.rsp,
            diag,
        ) {
            serial(diag.as_str());
        }
    }

    match action {
        traps::Action::Resume => traps::leave_trap(),
        traps::Action::Fatal => finish(false),
    }
}

#[cfg(euk_irq)]
static mut CONTROLLER: Option<pic::Pic<pic::HwPorts>> = None;
#[cfg(euk_irq)]
static CONTROLLER_READY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Runs in interrupt context (IF = 0, one CPU).
#[cfg(euk_irq)]
fn dispatch_irq(vector: u8) {
    // K2 first gives an active hardware IOAPIC controller the vector. Before that controller
    // is published, and in all non-K2 profiles, the existing PIC path remains unchanged.
    #[cfg(euk_k2_trap)]
    if k2_ioapic::dispatch(vector) {
        #[cfg(euk_k2_sched)]
        d3_demo::k2_sched_demo::interrupt_return_preempt();
        return;
    }
    // SAFETY: CONTROLLER is written once, before CONTROLLER_READY is set, and afterwards is
    // touched only with interrupts disabled (interrupt context, or `irq_selftest` between its
    // `cli` windows), so this is the only live reference.
    let ctrl = unsafe { &mut *(&raw mut CONTROLLER) };
    if let Some(c) = ctrl {
        irq::dispatch(&irq::IRQS, c, vector);
        #[cfg(euk_k2_sched)]
        d3_demo::k2_sched_demo::interrupt_return_preempt();
    }
}

#[cfg(euk_irq)]
fn with_pic<R>(f: impl FnOnce(&mut pic::Pic<pic::HwPorts>) -> R) -> R {
    // SAFETY: callers run with interrupts disabled; see `dispatch_irq`.
    match unsafe { &mut *(&raw mut CONTROLLER) } {
        Some(p) => f(p),
        None => fail("pic missing"),
    }
}

#[cfg(euk_irq)]
fn serial_hex(value: u64) {
    let mut buf = [b'0'; 18];
    buf[1] = b'x';
    for i in 0..16 {
        buf[2 + i] = b"0123456789abcdef"[((value >> (60 - 4 * i)) & 0xf) as usize];
    }
    serial(core::str::from_utf8(&buf).unwrap_or("?"));
}

#[cfg(euk_irq)]
fn serial_dec(mut value: u64) {
    let mut buf = [0u8; 20];
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    serial(core::str::from_utf8(&buf[at..]).unwrap_or("?"));
}

/// Waits (bounded) with interrupts enabled until `done()` holds; interrupts are disabled again
/// before returning. Returns whether the condition was reached.
#[cfg(euk_irq)]
fn wait_with_interrupts(done: impl Fn() -> bool) -> bool {
    // SAFETY: only called from `irq_selftest`, after the IDT is loaded, the PIC is initialised,
    // and every handler/lock requirement in irq.rs holds (handlers use atomics only).
    unsafe { irq::enable_interrupts() };
    let mut reached = false;
    for _ in 0..400_000_000u32 {
        if done() {
            reached = true;
            break;
        }
        core::hint::spin_loop();
    }
    // SAFETY: ring 0.
    unsafe { irq::disable_interrupts() };
    reached
}

/// C3 hardware-facing self-test. Order follows the C3 rules: IDT already loaded (trap_selftest),
/// controller initialised with every line masked, handlers registered, EOI path exercised, timer
/// started, and only then interrupts enabled, for bounded windows.
#[cfg(euk_irq)]
fn irq_selftest() {
    use timer::TimerSource;
    let limit = MAP_LIMIT as u64;

    // 1. Controller.
    // SAFETY: ring 0, interrupts disabled since `_start`; nothing else drives the PIC ports.
    let mut p = pic::Pic::with_default_base(unsafe { pic::HwPorts::new() });
    if p.init().is_err() {
        fail("pic init");
    }
    // SAFETY: first and only write; READY is set after it.
    unsafe { *(&raw mut CONTROLLER) = Some(p) };
    CONTROLLER_READY.store(true, core::sync::atomic::Ordering::Release);
    serial("EUK: PIC remapped to 0x20\n");

    // 2. ACPI discovery (read-only, bounded to the identity-mapped GiB).
    // K3 runs after U2 CR3 activation and must not scan legacy low-memory ACPI addresses.
    // K2 uses the identity-mapped branch to retain MADT topology for its opt-in IOAPIC test.
    #[cfg(euk_k3_runtime)]
    let (_madt, hpet_table): (Option<acpi::madt::Madt>, Option<hpet::HpetTable>) = {
        serial(
            "EUK: K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch\n",
        );
        (None, None)
    };
    #[cfg(not(euk_k3_runtime))]
    let (_madt, hpet_table): (Option<acpi::madt::Madt>, Option<hpet::HpetTable>) = {
        // SAFETY: non-K3 IRQ selftests run before U2 while 0..MAP_LIMIT is identity mapped.
        let reader = unsafe { acpi::IdentityReader::new(limit) };
        let madt = acpi::madt::discover_bios(&reader).ok();
        match madt.as_ref() {
            Some(m) => {
                serial("EUK: MADT cpus=");
                serial_dec(m.cpu_count as u64);
                serial(" ioapics=");
                serial_dec(m.ioapic_count as u64);
                serial(" lapic=");
                serial_hex(m.lapic_address);
                serial("\n");
                if apic::mmio_reachable(m.lapic_address, 0x1000, limit) {
                    serial("EUK: local APIC window mapped (driver not started in boot selftest)\n");
                } else {
                    serial("EUK: APIC MMIO outside bootstrap map; PIC fallback in use\n");
                }
            }
            None => serial("EUK: MADT unavailable\n"),
        }
        (madt, hpet::discover_bios(&reader).ok())
    };
    let hpet_reachable = hpet_table
        .is_some_and(|t| apic::mmio_reachable(t.base, hpet::HPET_WINDOW_LEN as u64, limit));
    let kind = timer::choose_source(hpet_table.is_some(), hpet_reachable);

    // 3. Timer source.
    let mut pit_source = pit::Pit::new(
        // SAFETY: ring 0; the PIT ports are not used elsewhere.
        unsafe { pic::HwPorts::new() },
    );
    let mut hpet_source = match (kind, hpet_table) {
        (timer::SourceKind::Hpet, Some(t)) => {
            // SAFETY: `hpet_reachable` proved the window lies inside the identity map.
            let mmio = unsafe { apic::VolatileMmio::new(t.base as usize, hpet::HPET_WINDOW_LEN) };
            hpet::Hpet::new(mmio, t.min_tick)
                .ok()
                .map(hpet::HpetTimer::new)
        }
        _ => None,
    };
    let source: &mut dyn TimerSource = match hpet_source.as_mut() {
        Some(h) => {
            serial("EUK: timer source HPET\n");
            h
        }
        None => {
            serial("EUK: timer source PIT\n");
            &mut pit_source
        }
    };
    let rate = match source.start_periodic(100) {
        Ok(r) => r,
        Err(_) => fail("timer start"),
    };
    if timer::CLOCK.configure(rate).is_err() {
        fail("timer rate");
    }
    let vector = irq::LEGACY_BASE; // IRQ0

    // 4. Unhandled-interrupt containment: nobody owns the vector, so the dispatcher must
    //    acknowledge each tick and mask the line at the threshold.
    with_pic(|p| p.unmask_irq(0)).unwrap_or_else(|_| fail("unmask irq0"));
    let storm =
        wait_with_interrupts(|| irq::IRQS.unhandled_count(vector) >= irq::UNHANDLED_MASK_THRESHOLD);
    if !storm {
        fail("no timer irq delivered");
    }
    let masked = with_pic(|p| p.masks() & 1 != 0);
    if !masked || irq::IRQS.unhandled_count(vector) != irq::UNHANDLED_MASK_THRESHOLD {
        fail("unhandled irq not contained");
    }
    serial("EUK: unhandled irq contained\n");

    // 5. Registered handler: ticks must be counted and acknowledged.
    if timer::install(&irq::IRQS, vector).is_err() {
        fail("timer install");
    }
    timer::CLOCK.reset();
    with_pic(|p| p.unmask_irq(0)).unwrap_or_else(|_| fail("unmask irq0"));
    if !wait_with_interrupts(|| timer::CLOCK.ticks() >= 5) {
        fail("timer ticks not counted");
    }
    with_pic(|p| p.mask_irq(0)).unwrap_or_else(|_| fail("mask irq0"));
    source.stop();
    let ticks = timer::CLOCK.ticks();
    let ns = timer::CLOCK.now_ns().unwrap_or(0);
    if timer::uninstall(&irq::IRQS, vector).is_err() {
        fail("timer uninstall");
    }
    serial("EUK: PIC timer ok ticks=");
    serial_dec(ticks);
    serial(" ns=");
    serial_dec(ns);
    serial("\n");

    // 6. Quiesce: everything masked, interrupts off.
    with_pic(|p| p.disable_all()).unwrap_or_else(|_| fail("pic quiesce"));

    // The opt-in K2 profile proves a real MADT-routed IOAPIC interrupt.
    #[cfg(euk_k2_trap)]
    {
        let topology = _madt
            .as_ref()
            .unwrap_or_else(|| fail("K2 requires ACPI MADT"));
        if let Err(error) = k2_ioapic::run(topology, limit) {
            serial("EUK: IOAPIC selftest refused: ");
            serial(error);
            serial("\n");
            fail("K2 IOAPIC delivery");
        }
    }
    serial("EUK: irq selftest ok\n");
}

#[cfg(all(euk_traps, not(euk_high_half)))]
fn trap_selftest() {
    if unsafe { traps::init_bsp(MAP_LIMIT as u64) }.is_err() {
        fail("trap setup");
    }

    serial("EUK: GDT/TSS/IDT loaded\n");

    #[cfg(fault_trap_ud)]
    unsafe {
        asm!("ud2", options(noreturn));
    }

    #[cfg(fault_trap_df)]
    unsafe {
        asm!("mov rsp, 0x80000000", "int3", options(noreturn));
    }

    #[cfg(not(any(fault_trap_ud, fault_trap_df)))]
    {
        unsafe {
            asm!("int3");
        }
        serial("EUK: breakpoint returned\n");
    }
}
/// All unsafe loader accesses stay inside the mapped GiB with bounded lengths.
/// Loader authenticity and physical RAM validity are bootloader trust assumptions.
unsafe fn read32(address: usize) -> u32 {
    unsafe { core::ptr::read_unaligned(address as *const u32) }
}
#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(magic: u32, info: u32) -> ! {
    serial("EUK: x86-64 long mode\n");
    if magic != 0x2badb002 {
        fail("boot magic");
    }
    #[cfg_attr(fault_handoff, allow(unused_variables))]
    let info = info as usize;
    #[cfg(fault_handoff)]
    let info = MAP_LIMIT - 4;
    if info < 4096 || info.checked_add(52).is_none_or(|end| end > MAP_LIMIT) {
        fail("handoff bounds");
    }
    let flags = unsafe { read32(info) };
    #[cfg(fault_map_missing)]
    let flags = flags & !(1 << 6);
    if flags & (1 << 6) == 0 {
        fail("memory map missing");
    }
    #[cfg_attr(fault_map_length, allow(unused_variables))]
    let length = unsafe { read32(info + 44) } as usize;
    #[cfg(fault_map_length)]
    let length = 65537;
    let address = unsafe { read32(info + 48) } as usize;
    if length == 0
        || length > 65536
        || address < 4096
        || address
            .checked_add(length)
            .is_none_or(|end| end > MAP_LIMIT)
    {
        fail("memory map bounds");
    }
    let bytes = unsafe { core::slice::from_raw_parts(address as *const u8, length) };
    #[cfg(fault_map_truncated)]
    let bytes = &bytes[..3];
    let mut regions = [Region {
        start: 0,
        end: 0,
        kind: 0,
    }; 128];
    let count = match parse_map(bytes, &mut regions) {
        Ok(n) => n,
        Err(_) => fail("memory map invalid"),
    };
    if !regions[..count]
        .iter()
        .any(|r| memory::usable_pages(*r, 16 * 1024 * 1024, MAP_LIMIT as u64).is_some())
    {
        fail("usable memory missing");
    }
    serial("EUK: bounded memory map parsed\n");

    let mut alloc = KernelAllocator::new();
    if let Err(reason) = init_physical_memory(
        info as u64,
        address as u64,
        length as u64,
        &regions[..count],
        &mut alloc,
    ) {
        fail(reason);
    }

    boot_tail(
        alloc,
        &regions[..count],
        None,
        info as u64,
        address as u64,
        length as u64,
    )
}
/// Everything after physical-memory reservation: shared verbatim by the Multiboot and UEFI entry
/// paths (frame-allocator handoff, kernel heap, optional self-tests).
#[inline(never)]
#[cfg_attr(not(euk_smp), allow(unused_variables))]
fn boot_tail(
    mut alloc: KernelAllocator,
    regions: &[Region],
    normalized: Option<&[memmap_norm::Interval]>,
    info: u64,
    address: u64,
    length: u64,
) -> ! {
    // Verify one real page is allocated outside the protected bootstrap prefix.
    let probe_page = match alloc.alloc_pages(1) {
        Ok(page) if page.start() >= BOOTSTRAP_PREFIX && page.end() <= MAP_LIMIT as u64 => {
            page.start()
        }
        _ => fail("early allocator self-check"),
    };

    if alloc.check_invariants().is_err() {
        fail("early allocator audit");
    }
    // Transfer all remaining usable pages to the persistent frame allocator.
    let frames_ptr = core::ptr::addr_of_mut!(PHYSICAL_FRAMES);
    let frames = unsafe { &mut *frames_ptr };
    // UEFI already has a validated normalized map; Multiboot normalizes its raw map here.
    let mut handoff_storage = [memmap_norm::Interval::EMPTY; memmap_norm::MAX_OUT];
    let handoff_map = match normalized {
        Some(map) => map,
        None => {
            let count = match memmap_norm::normalize_regions(regions, &mut handoff_storage) {
                Ok(n) => n,
                Err(_) => fail("physical handoff map normalize"),
            };
            &handoff_storage[..count]
        }
    };
    if phys_handoff::handoff_with_map(&mut alloc, frames, handoff_map, MAP_LIMIT as u64).is_err() {
        fail("physical frame handoff");
    }
    if alloc.check_invariants().is_err() {
        fail("early allocator post-handoff audit");
    }
    if frames.check_invariants().is_err() {
        fail("physical frame allocator audit");
    }
    if h2::lifecycle::boot_self_check(frames).is_err() {
        fail("H2 ownership self-check");
    }
    serial("EUK: physical frame allocator ready\n");

    // The bootstrap page tables identity-map the first GiB. Mission D's
    // allocator is bounded to that same physical ceiling. This is a direct
    // map only; no general page-table mapping or heap expansion is assumed.
    let mut mapper = unsafe { heap_backing::IdentityMapper::new(MAP_LIMIT as u64) };
    let mut backing = match heap_backing::acquire(frames, 32, &mut mapper) {
        Ok(region) => region,
        Err(_) => fail("heap backing acquisition"),
    };
    let heap_ptr = core::ptr::addr_of_mut!(KERNEL_HEAP);
    let heap = unsafe { &mut *heap_ptr };
    if unsafe { heap.initialize(backing.base(), backing.bytes()) }.is_err() {
        if unsafe { backing.release_uninitialized(frames) }.is_err() {
            fail("heap initialization rollback");
        }
        fail("heap initialization");
    }
    // Retain the frame token for the complete lifetime of the heap.
    unsafe {
        *core::ptr::addr_of_mut!(KERNEL_HEAP_BACKING) = Some(backing);
    }
    if heap.audit().is_err() {
        fail("kernel heap audit");
    }
    let layout = match core::alloc::Layout::from_size_align(64, 16) {
        Ok(layout) => layout,
        Err(_) => fail("heap self-test layout"),
    };
    let allocation = match heap.allocate(layout) {
        Ok(token) => token,
        Err(_) => fail("heap self-test allocation"),
    };
    let pointer = match heap.allocation_pointer(allocation) {
        Ok(pointer) => pointer,
        Err(_) => fail("heap self-test pointer"),
    };
    // SAFETY: this token bounds the pointer to the mapped, exclusively owned
    // bootstrap heap region; boot is still BSP-only with interrupts disabled.
    unsafe {
        pointer.as_ptr().write(0xE5);
    }
    if heap.audit().is_err() || heap.deallocate(allocation).is_err() || heap.audit().is_err() {
        fail("heap self-test audit");
    }
    serial("EUK: kernel heap ready\\n");

    // Preserve the opt-in PCI discovery path when the shared boot tail is used by UEFI.
    #[cfg(euk_pci)]
    pci_selftest();
    // BIOS ACPI discovery reads the BDA at 0x40e; cache the validated MADT before
    // U2 intentionally removes the null page from the high-half root.
    #[cfg(euk_smp)]
    let smp_madt = Some(smp_boot::discover_madt());
    #[cfg(not(euk_smp))]
    let smp_madt: Option<acpi::madt::Madt> = None;
    #[cfg(euk_vm_selftest)]
    vm_selftest::run(frames, MAP_LIMIT as u64);

    #[cfg(all(euk_traps, not(euk_high_half)))]
    trap_selftest();
    // A high-half runtime loads its final IDT/TSS in U4 below, so defer the C3 PIC/IRQ
    // self-test until that point. Low-half profiles retain the original ordering.
    #[cfg(all(euk_irq, not(euk_high_half)))]
    irq_selftest();
    #[cfg(all(euk_smp, not(euk_high_half)))]
    smp_boot::run(
        smp_madt.expect("SMP MADT was discovered before U2"),
        regions,
        info,
        address,
        length,
    );

    #[cfg(all(euk_smp, euk_high_half))]
    smp_boot::prepare_trampoline(regions, info, address, length);

    #[cfg(euk_high_half)]
    hh::activate::<32>(frames, regions, probe_page, info, address, length, smp_madt);
    #[cfg(not(euk_high_half))]
    after_boot()
}

#[cfg(euk_pci)]
fn pci_serial_hex(value: u64) {
    let mut buf = [b'0'; 16];
    for (i, byte) in buf.iter_mut().enumerate() {
        *byte = b"0123456789abcdef"[((value >> (60 - 4 * i)) & 0xf) as usize];
    }
    serial("0x");
    serial(core::str::from_utf8(&buf).unwrap_or("????????????????"));
}

#[cfg(euk_pci)]
fn pci_serial_dec(mut value: usize) {
    let mut buf = [0u8; 20];
    let mut at = buf.len();
    if value == 0 {
        at -= 1;
        buf[at] = b'0';
    }
    while value != 0 {
        at -= 1;
        buf[at] = b'0' + (value % 10) as u8;
        value /= 10;
    }
    serial(core::str::from_utf8(&buf[at..]).unwrap_or("?"));
}

#[cfg(euk_pci)]
fn pci_selftest() {
    // G1 runs on the BSP after memory/heap setup and before SMP startup.
    // SAFETY: kernel executes at CPL0; CLI establishes the required no-interrupt window.
    unsafe {
        asm!("cli", options(nomem, nostack));
    }
    // SAFETY: IF=0 and no other CPU has been started in this boot path.
    let io = unsafe { pci::HardwareConfigAccess::new() };
    let mut config = pci::ConfigMechanism1::new(io);
    // SAFETY: these static objects are used only by this single opt-in BSP execution.
    let registry = unsafe { &mut *core::ptr::addr_of_mut!(G1_PCI_REGISTRY) };
    let inventory = unsafe { &mut *core::ptr::addr_of_mut!(G1_PCI_INVENTORY) };
    if let Err(error) = pci::discover_into(&mut config, registry, inventory) {
        serial("EUK PCI FAIL code=");
        pci_serial_dec(usize::from(error.code()));
        serial("\n");
        finish(false);
    }
    serial("EUK PCI: discovered=");
    pci_serial_dec(inventory.len());
    serial(" registered=");
    pci_serial_dec(registry.len());
    serial(" segment=0\n");
    for function in inventory.iter() {
        serial("EUK PCI: ");
        pci_serial_hex(u64::from(function.raw.bus));
        serial(":");
        pci_serial_hex(u64::from(function.raw.dev));
        serial(".");
        pci_serial_hex(u64::from(function.raw.func));
        serial(" vendor=");
        pci_serial_hex(u64::from(function.raw.vendor));
        serial(" device=");
        pci_serial_hex(u64::from(function.raw.device));
        serial(" class=");
        pci_serial_hex(u64::from(function.class_code));
        serial(":");
        pci_serial_hex(u64::from(function.subclass));
        serial(":");
        pci_serial_hex(u64::from(function.programming_interface));
        serial(" revision=");
        pci_serial_hex(u64::from(function.revision_id));
        serial("\n");
    }
    serial(
        "EUK PCI: discovery complete; drivers_started=0 bus_master=0 BAR_sizing=disabled ECAM=disabled\n",
    );
}

// ---------------------------------------------------------------------------------------------
// Mission U1: UEFI entry path (build.py --uefi). `euk_uefi_entry` in entry.S establishes the CPU
// and stack state, then calls `kernel_main_uefi` with the physical address of the loader's
// BootInfo v1. Everything below runs only on that path; the Multiboot path never reaches it.
// ---------------------------------------------------------------------------------------------
#[cfg(euk_uefi)]
unsafe extern "C" {
    fn euk_uefi_entry();
}

#[cfg(euk_uefi)]
fn uefi_hex(value: u64) {
    serial("0x");
    let mut started = false;
    for shift in (0..16).rev() {
        let nibble = ((value >> (shift * 4)) & 0xf) as u8;
        if nibble != 0 || started || shift == 0 {
            started = true;
            let c = if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            };
            let buf = [c];
            if let Ok(t) = core::str::from_utf8(&buf) {
                serial(t);
            }
        }
    }
}

#[cfg(euk_uefi)]
fn uefi_dec(mut value: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    if let Ok(t) = core::str::from_utf8(&buf[i..]) {
        serial(t);
    }
}

/// Reads loader memory through the bootstrap identity map. Every range is bounds-checked against
/// MAP_LIMIT before the volatile copy, so a hostile address fails instead of faulting.
#[cfg(euk_uefi)]
struct IdentityPhys;
#[cfg(euk_uefi)]
impl uefi_boot::PhysRead for IdentityPhys {
    fn read(&self, addr: u64, dst: &mut [u8]) -> Result<(), ()> {
        let end = addr.checked_add(dst.len() as u64).ok_or(())?;
        if addr < 4096 || end > MAP_LIMIT as u64 {
            return Err(());
        }
        for (i, b) in dst.iter_mut().enumerate() {
            // SAFETY: [addr, end) lies inside the identity-mapped first GiB (checked above).
            *b = unsafe { core::ptr::read_volatile((addr as usize + i) as *const u8) };
        }
        Ok(())
    }
}

#[cfg(euk_uefi)]
static mut UEFI_REGIONS: [bootinfo::MemRegion; 256] = [bootinfo::MemRegion {
    start: 0,
    size: 0,
    kind: 0,
    _pad: 0,
}; 256];
#[cfg(euk_uefi)]
static mut UEFI_NORMALIZED: [memmap_norm::Interval; memmap_norm::MAX_OUT] =
    [memmap_norm::Interval::EMPTY; memmap_norm::MAX_OUT];

#[cfg(euk_uefi)]
#[unsafe(no_mangle)]
pub extern "C" fn kernel_main_uefi(info_paddr: u64) -> ! {
    serial("EUK: UEFI entry adapter reached\n");
    // SAFETY: single boot CPU, interrupts disabled; these statics are used only here.
    let regions = unsafe { &mut *core::ptr::addr_of_mut!(UEFI_REGIONS) };
    let normalized = unsafe { &mut *core::ptr::addr_of_mut!(UEFI_NORMALIZED) };

    let (info, count) =
        match uefi_boot::read_handoff(&IdentityPhys, info_paddr, MAP_LIMIT as u64, regions) {
            Ok(v) => v,
            Err(e) => fail(e.as_str()),
        };
    // The existing boot-foundation boundary: ABI validation, region validation, deterministic
    // normalization and audit. Nothing below this line sees an unvalidated map.
    let boot = match boot_foundation::ValidatedBoot::validate(&info, &regions[..count], normalized)
    {
        Ok(b) => b,
        Err(_) => fail("uefi boot info validation"),
    };
    let kernel_start = core::ptr::addr_of!(__kernel_start) as u64;
    let kernel_end = core::ptr::addr_of!(__kernel_end) as u64;
    if let Err(e) = uefi_boot::check_kernel(
        &info,
        kernel_start,
        kernel_end,
        euk_uefi_entry as usize as u64,
    ) {
        fail(e.as_str());
    }
    let usable = boot.usable_ranges().count();
    serial("EUK: UEFI BootInfo v1 validated regions=");
    uefi_dec(count as u64);
    serial(" normalized=");
    uefi_dec(boot.normalized.len() as u64);
    serial(" usable-ranges=");
    uefi_dec(usable as u64);
    serial("\nEUK: UEFI kernel=");
    uefi_hex(info.kernel_phys_start);
    serial("-");
    uefi_hex(info.kernel_phys_end);
    serial(" entry=");
    uefi_hex(info.kernel_entry);
    serial("\n");
    if info.flags & bootinfo::FLAG_FRAMEBUFFER != 0 {
        serial("EUK: UEFI framebuffer paddr=");
        uefi_hex(info.framebuffer_paddr);
        serial(" size=");
        uefi_hex(info.framebuffer_size);
        serial("\n");
    } else {
        serial("EUK: UEFI framebuffer absent\n");
    }
    if info.flags & bootinfo::FLAG_ACPI_RSDP != 0 {
        // The RSDP lives in firmware memory the loader reported as ACPI-reclaim/NVS or reserved,
        // which is inside the identity map on every platform EUK supports so far. Check the
        // signature rather than trusting the pointer.
        let mut sig = [0u8; 8];
        if uefi_boot::PhysRead::read(&IdentityPhys, info.rsdp_paddr, &mut sig).is_err()
            || &sig != b"RSD PTR "
        {
            fail("uefi rsdp signature");
        }
        serial("EUK: UEFI ACPI RSDP=");
        uefi_hex(info.rsdp_paddr);
        serial(" signature ok\n");
    } else {
        serial("EUK: UEFI ACPI RSDP absent\n");
    }

    // The same reservation and early-allocator setup the Multiboot path uses: kernel image,
    // BootInfo object, memory-map storage and the bootstrap prefix are protected before any range
    // is offered.
    let mut alloc = KernelAllocator::new();
    let map_bytes = (count * bootinfo::MEM_REGION_SIZE) as u64;
    if let Err(reason) = init_physical_memory_intervals(
        boot.normalized,
        info_paddr,
        bootinfo::SIZE as u64,
        info.memmap_paddr,
        map_bytes,
        &mut alloc,
    ) {
        fail(reason);
    }
    serial("EUK: UEFI physical memory reserved\n");
    boot_tail(
        alloc,
        &[],
        Some(boot.normalized),
        info_paddr,
        info.memmap_paddr,
        map_bytes,
    )
}

#[cfg(not(euk_d3_demo))]
fn after_boot() -> ! {
    serial("EUK BOOT_OK\n");
    finish(true)
}
#[cfg(euk_d3_demo)]
fn after_boot() -> ! {
    d3_demo::run()
}
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    fail("Rust panic")
}

#[cfg(euk_smp)]
mod smp_boot {
    use super::*;
    use crate::apic::Mode;
    use crate::smp::local_apic::ApicAccess;
    use crate::smp::ticket_lock::TicketLock;
    use crate::smp::{MAX_CPUS, cpu_local, fpu, local_apic, startup, timer, topology};
    use core::fmt::Write;

    // High-half AP stacks live in the kernel image, not below the physical identity-map limit.
    #[cfg(euk_high_half)]
    unsafe extern "C" {
        static __hh_stack_top: u8;
    }

    static SERIAL_LOCK: TicketLock<()> = TicketLock::new(());

    struct Line {
        buf: [u8; 192],
        len: usize,
    }
    impl Write for Line {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            for b in s.bytes() {
                if self.len < self.buf.len() - 1 {
                    self.buf[self.len] = b;
                    self.len += 1;
                }
            }
            Ok(())
        }
    }

    /// One whole line, atomically with respect to every other CPU's lines.
    pub fn log(args: core::fmt::Arguments) {
        let mut l = Line {
            buf: [0; 192],
            len: 0,
        };
        let _ = l.write_fmt(args);
        l.buf[l.len] = b'\n';
        l.len += 1;
        let _g = SERIAL_LOCK.lock();
        if let Ok(text) = core::str::from_utf8(&l.buf[..l.len]) {
            serial(text);
        }
    }

    macro_rules! slog {
        ($($t:tt)*) => { log(format_args!($($t)*)) };
    }
    #[allow(unused_imports)]
    pub(super) use slog;

    fn die(reason: &str) -> ! {
        slog!("EUK FAIL: SMP {}", reason);
        finish(false)
    }

    fn overlaps(a: u64, alen: u64, b: u64, blen: u64) -> bool {
        a < b.saturating_add(blen) && b < a.saturating_add(alen)
    }

    /// What every AP runs after it checked in.
    fn ap_main(cpu: u32) -> ! {
        let me = cpu_local::current();
        slog!("EUK: SMP AP {} online apic={}", cpu, me.apic());
        let _ = crate::smp::ipi::announce_online(&mut crate::smp::ipi::HwSender);
        #[cfg(euk_k3_runtime)]
        crate::k3::runtime::ap_enter(cpu);
        #[cfg(not(euk_k3_runtime))]
        loop {
            if sched_smp::armed() {
                sched_smp::enter();
            }
            // SAFETY: idle loop; interrupts wake the CPU.
            unsafe { asm!("sti", "hlt", options(nomem, nostack)) };
        }
    }

    /// Performs the only BIOS low-memory scan before U2 removes the null page.
    pub fn discover_madt() -> acpi::madt::Madt {
        // SAFETY: called on the BSP before the high-half CR3 transition, while the
        // firmware identity window is still active.
        let reader = unsafe { acpi::IdentityReader::new(MAP_LIMIT as u64) };
        acpi::madt::discover_bios(&reader).unwrap_or_else(|_| die("MADT discovery failed"))
    }

    pub fn prepare_trampoline(regions: &[Region], info: u64, map_addr: u64, map_len: u64) {
        let avail: [(u64, u64, bool); 128] = {
            let mut a = [(0, 0, false); 128];
            for (i, r) in regions.iter().take(128).enumerate() {
                a[i] = (r.start, r.end, r.kind == 1);
            }
            a
        };
        let n = regions.len().min(128);
        if !startup::region_available(
            &avail[..n],
            startup::TRAMPOLINE_BASE,
            startup::TRAMPOLINE_REGION_LEN,
        ) {
            die("trampoline code and parameter pages are not free RAM");
        }
        if overlaps(
            startup::TRAMPOLINE_BASE,
            startup::TRAMPOLINE_REGION_LEN,
            info,
            116,
        ) || overlaps(
            startup::TRAMPOLINE_BASE,
            startup::TRAMPOLINE_REGION_LEN,
            map_addr,
            map_len,
        ) {
            die("trampoline region overlaps boot information");
        }
        startup::set_ap_main(ap_main);
        // SAFETY: both pages are reserved and writable under the bootstrap root; U2 later maps
        // the code page RX and the separate parameter page RW/NX before AP startup.
        if unsafe { startup::install_trampoline() }.is_err() {
            die("trampoline install");
        }
    }

    pub fn run(madt: acpi::madt::Madt, regions: &[Region], info: u64, map_addr: u64, map_len: u64) {
        // 1. APIC hardware setup on the BSP using the prevalidated firmware topology.
        // SAFETY: CPUID exists (bootstrap verified it).
        let Some(info_cpu) = (unsafe { cpu::CpuInfo::detect() }) else {
            die("CPUID detect")
        };
        let want = if cfg!(euk_smp_x2apic) {
            Mode::X2Apic
        } else {
            Mode::XApic
        };
        let mode = match apic::select_mode(&info_cpu, want) {
            Ok(m) => m,
            Err(_) => die("requested APIC mode unsupported"),
        };
        // SAFETY: ring 0, IF=0, IDT loaded by trap_selftest (spurious gate present).
        let bsp_apic = match unsafe { local_apic::init_this_cpu(mode, madt.lapic_address, true) } {
            Ok(id) => id,
            Err(_) => die("BSP local APIC init failed"),
        };
        let topo = match topology::Topology::build(
            madt.cpus(),
            madt.lapic_address,
            bsp_apic,
            mode,
            MAX_CPUS,
        ) {
            Ok(t) => t,
            Err(_) => die("topology invalid"),
        };
        slog!(
            "EUK: SMP topology cpus={} bsp_apic={} mode={} dropped={}",
            topo.count(),
            bsp_apic,
            if mode == Mode::X2Apic {
                "x2apic"
            } else {
                "xapic"
            },
            topo.dropped
        );

        // 2. BSP per-CPU state, clocks and FPU.
        // SAFETY: ring 0 after trap_selftest loaded the IDT.
        if unsafe { cpu_local::capture_bsp_idt() }.is_err() {
            die("IDT capture failed");
        }
        let rsp: u64;
        // SAFETY: reading RSP.
        unsafe { asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags)) };
        if cpu_local::init_slot(0, bsp_apic, (rsp + 15) & !15).is_err() {
            die("BSP slot");
        }
        cpu_local::cpu(0)
            .map(|c| c.transition(cpu_local::CpuState::Offline, cpu_local::CpuState::Online));
        if cpu_local::install_gs(0).is_err() {
            die("BSP GS base");
        }
        // SAFETY: ring 0, IF=0.
        match unsafe { timer::calibrate_tsc() } {
            Ok(khz) => slog!("EUK: SMP tsc={} kHz", khz),
            Err(_) => die("TSC calibration"),
        }
        // SAFETY: ring 0, IF=0, BSP LAPIC initialised.
        match unsafe { timer::calibrate_lapic() } {
            Ok(khz) => slog!("EUK: SMP lapic timer={} kHz (div16)", khz),
            Err(_) => die("LAPIC timer calibration"),
        }
        // SAFETY: ring 0, IF=0.
        match unsafe { fpu::init_this_cpu() } {
            Ok(p) => slog!("EUK: SMP fpu mode={:?} area={}", p.mode, p.area),
            Err(_) => die("FPU init"),
        }

        // 3. Start the APs.
        #[cfg(not(euk_high_half))]
        {
            let avail: [(u64, u64, bool); 128] = {
                let mut a = [(0, 0, false); 128];
                for (i, r) in regions.iter().take(128).enumerate() {
                    a[i] = (r.start, r.end, r.kind == 1);
                }
                a
            };
            let n = regions.len().min(128);
            if !startup::region_available(&avail[..n], startup::TRAMPOLINE_BASE, 0x1000) {
                die("trampoline page is not free RAM");
            }
            if overlaps(startup::TRAMPOLINE_BASE, 0x1000, info, 116)
                || overlaps(startup::TRAMPOLINE_BASE, 0x1000, map_addr, map_len)
            {
                die("trampoline page overlaps boot information");
            }
            startup::set_ap_main(ap_main);
            // SAFETY: ring 0; page verified as free RAM, identity mapped, no AP running.
            if unsafe { startup::install_trampoline() }.is_err() {
                die("trampoline install");
            }
        }
        #[cfg(euk_high_half)]
        let ap_stack_map_limit = core::ptr::addr_of!(__hh_stack_top) as u64;
        #[cfg(not(euk_high_half))]
        let ap_stack_map_limit = MAP_LIMIT as u64;
        let mut plat = startup::HwPlatform {
            map_limit: ap_stack_map_limit,
        };
        let report = startup::start_all(&mut plat, &topo, &startup::Timeouts::DEFAULT);
        for (i, e) in report.errors.iter().enumerate() {
            if let Some(e) = e {
                slog!("EUK: SMP AP {} FAILED: {:?}", i, e);
            }
        }
        let online = cpu_local::online_count();
        slog!(
            "EUK: SMP online={} of {} (failed={})",
            online,
            topo.count(),
            report.failed
        );
        if report.failed != 0 || online as usize != topo.count() {
            die("not every CPU came online");
        }
        slog!("EUK: SMP startup ok");
        // SAFETY: IDT, GDT/TSS and the local APIC are live on the BSP; enabling interrupts is
        // required by every test below.
        unsafe { asm!("sti", options(nomem, nostack)) };
        interrupt_tests(&topo);
        #[cfg(euk_k3_runtime)]
        prepare_k3_legacy_pic(&topo);
        // The standalone SMP scheduler stress loop is terminal. K3/K4 integration
        // must return to the ring-3 process runtime after the shared SMP checks.
        #[cfg(not(euk_k3_runtime))]
        sched_smp::run(topo.count(), ap_stack_map_limit);
    }

    // ---- shared helpers --------------------------------------------------------------------
    #[cfg(euk_k3_runtime)]
    fn stop_ap_timer(_: usize) {
        if timer::stop_this_cpu().is_err() {
            die("AP local-APIC timer quiesce failed");
        }
    }

    /// Returns the BSP to legacy PIC virtual-wire delivery after the K4 SMP stress
    /// tests. K3's single-BSP runtime owns the PIT/PIC timer path, so no LAPIC
    /// periodic timer may remain active and the BSP LINT0 ExtINT input must be
    /// unmasked before irq_selftest() and the K3 process runtime begin.
    #[cfg(euk_k3_runtime)]
    fn prepare_k3_legacy_pic(topo: &topology::Topology) {
        // Stop BSP interrupt delivery before changing the per-CPU LAPIC timer mode.
        // APs still accept the call-function IPIs used below while the BSP has IF=0.
        unsafe { asm!("cli", options(nomem, nostack)) };
        timer::clear_tick_hook();
        for cpu in online_aps(topo.count()) {
            if ipi::call_on(&mut HwSender, cpu, stop_ap_timer, 0, SPIN).is_err() {
                die("AP local-APIC timer quiesce IPI failed");
            }
        }
        if timer::stop_this_cpu().is_err() {
            die("BSP local-APIC timer quiesce failed");
        }
        // xAPIC/x2APIC delivery mode 111b selects ExtINT on LINT0. This
        // restores the firmware virtual-wire path from the legacy PIC to the BSP.
        if let Ok(mut lapic) = local_apic::hw() {
            lapic.write(crate::apic::REG_LINT0, 7 << 8);
        } else {
            die("BSP local-APIC unavailable while restoring PIC ExtINT");
        }
        slog!("EUK: SMP LAPIC timers quiesced; BSP legacy PIC ExtINT restored");
    }

    use crate::smp::ipi::{self, HwSender, IpiKind};
    use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

    const SPIN: u64 = 400_000_000;

    fn wait_until(us: u64, mut f: impl FnMut() -> bool) -> bool {
        let limit = timer::us_to_tsc(us).unwrap_or(u64::MAX);
        let t0 = timer::now_tsc();
        while !f() {
            if timer::now_tsc().wrapping_sub(t0) > limit {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }

    fn online_aps(n: usize) -> impl Iterator<Item = u32> {
        (1..n as u32).filter(|&c| cpu_local::cpu(c).is_some_and(|s| s.is_online()))
    }

    static CALL_HITS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
    static CALL_WRONG_CPU: AtomicU32 = AtomicU32::new(0);
    fn call_probe(arg: usize) {
        let me = cpu_local::current_id() as usize;
        if arg != me + 100 {
            CALL_WRONG_CPU.fetch_add(1, Ordering::SeqCst);
        }
        CALL_HITS[me].fetch_add(1, Ordering::SeqCst);
    }

    static LOCK_VALUE: crate::smp::ticket_lock::TicketLock<(u64, u64)> =
        crate::smp::ticket_lock::TicketLock::new((0, 0));
    fn contend(iterations: usize) {
        for _ in 0..iterations {
            LOCK_VALUE.lock().0 += 1; // non-atomic: only the lock protects it
        }
    }
    fn tick_takes_lock() {
        LOCK_VALUE.lock().1 += 1;
    }
    fn start_timer_here(_: usize) {
        let _ = timer::start_this_cpu();
    }

    fn interrupt_tests(topo: &topology::Topology) {
        let n = topo.count();
        let aps = || online_aps(n);
        let ap_count = aps().count() as u64;

        // IPI delivery: BSP -> every AP (reschedule), every AP -> BSP (cpu-online).
        for c in aps() {
            if ipi::send(&mut HwSender, IpiKind::Reschedule, c).is_err() {
                die("reschedule IPI send failed");
            }
        }
        let got = wait_until(2_000_000, || {
            aps().all(|c| {
                cpu_local::cpu(c).is_some_and(|s| s.ipi_handled[0].load(Ordering::Acquire) >= 1)
            })
        });
        if !got {
            die("reschedule IPI not handled by every AP");
        }
        if !aps().all(|c| cpu_local::cpu(c).is_some_and(|s| s.need_resched.load(Ordering::Acquire)))
        {
            die("reschedule IPI did not set need_resched");
        }
        let want_mask = aps().fold(0u64, |m, c| m | 1 << c);
        if !wait_until(2_000_000, || {
            ipi::announced_mask() & want_mask == want_mask
                && (ap_count == 0 || ipi::online_ipis_seen() >= 1)
        }) {
            die("cpu-online IPIs not received by BSP");
        }
        slog!(
            "EUK: SMP ipi ok bsp->ap reschedule={} ap->bsp online={}",
            ap_count,
            ipi::online_ipis_seen()
        );

        // Call-function: runs on the target CPU.
        for c in aps() {
            if ipi::call_on(&mut HwSender, c, call_probe, c as usize + 100, SPIN).is_err() {
                die("call-function failed");
            }
        }
        if !aps().all(|c| CALL_HITS[c as usize].load(Ordering::SeqCst) == 1)
            || CALL_WRONG_CPU.load(Ordering::SeqCst) != 0
        {
            die("call-function ran on the wrong CPU");
        }
        slog!("EUK: SMP call-function ok targets={}", ap_count);

        // Per-CPU local-APIC timers, with a tick hook that takes a lock (interrupt-context lock).
        timer::set_tick_hook(tick_takes_lock);
        start_timer_here(0);
        for c in aps() {
            if ipi::call_on(&mut HwSender, c, start_timer_here, 0, SPIN).is_err() {
                die("timer start call failed");
            }
        }
        let all = || {
            (0..n as u32).filter(|&c| c == 0 || cpu_local::cpu(c).is_some_and(|s| s.is_online()))
        };
        if !wait_until(3_000_000, || {
            all().all(|c| {
                cpu_local::cpu(c).is_some_and(|s| s.timer_ticks.load(Ordering::Acquire) >= 25)
            })
        }) {
            die("per-CPU timer ticks missing");
        }
        for c in all() {
            if let Some(s) = cpu_local::cpu(c) {
                slog!(
                    "EUK: SMP timer cpu={} ticks={}",
                    c,
                    s.timer_ticks.load(Ordering::Acquire)
                );
            }
        }
        slog!("EUK: SMP timer ok cpus={}", all().count());

        // Lock contention: all CPUs hammer one ticket lock (APs in IPI context, BSP in thread
        // context while its own tick interrupt also takes the lock).
        const ITER: usize = 20_000;
        for c in aps() {
            if ipi::post_call(&mut HwSender, c, contend, ITER, SPIN).is_err() {
                die("contention post failed");
            }
        }
        contend(ITER);
        for c in aps() {
            if ipi::wait_call(c, SPIN * 4).is_err() {
                die("contention wait failed");
            }
        }
        let (count, hook) = *LOCK_VALUE.lock();
        let expect = ITER as u64 * (ap_count + 1);
        if count != expect {
            slog!("EUK: SMP lock count={} expected={}", count, expect);
            die("ticket lock lost updates");
        }
        slog!(
            "EUK: SMP lock ok total={} contended={} tick-hook-hits={}",
            count,
            LOCK_VALUE.contended(),
            hook
        );

        shootdown_test(n);
        fpu_isr_test();
    }

    // ---- multi-CPU scheduler test ----------------------------------------------------------
    // One `Kernel` per CPU in a `Cluster`; worker threads on real kernel stacks, switched by the
    // real context-switch code on every CPU, preempted by the per-CPU LAPIC timer, with eager
    // per-thread FPU switching. All workers start on CPU 0 and are spread by migrating
    // never-run threads; a waiter on CPU 1 is woken from CPU 0 (reschedule IPI).
    mod sched_smp {
        use super::*;
        use crate::dispatch::{self, Cluster, CpuHooks, GHandle};
        use crate::kstack::{GUARD_BYTES, StackPool};
        use crate::kthread::{Config, MemError, StackMemory, ThreadParams};
        use crate::spin::SpinLock;
        use crate::switch;
        use crate::thread::{BlockReason, Priority};

        unsafe extern "C" {
            static __text_start: u8;
            static __text_end: u8;
        }

        pub const CPUS: usize = 4;
        const SLOTS: usize = 10;
        const STACK_BYTES: u64 = 16 * 1024;
        const POOL_BYTES: usize = SLOTS * (STACK_BYTES + GUARD_BYTES) as usize;
        const ROUNDS: u32 = 16;
        const MAX_WORKERS: usize = 2 * CPUS;
        const WAITER_ARG: u64 = 1000;
        const WAKER_ARG: u64 = 1001;

        const _: () = assert!(core::mem::size_of::<fpu::FpuState>() == dispatch::FPU_BYTES);
        const _: () = assert!(core::mem::align_of::<fpu::FpuState>() <= 64);

        #[repr(C, align(4096))]
        struct PoolMem([u8; POOL_BYTES]);
        static mut POOLS: [PoolMem; CPUS] = [const { PoolMem([0; POOL_BYTES]) }; CPUS];

        struct RawMem {
            lo: usize,
            hi: usize,
        }
        impl RawMem {
            fn span(&self, addr: u64, len: usize) -> Result<usize, MemError> {
                let a = usize::try_from(addr).map_err(|_| MemError)?;
                let e = a.checked_add(len).ok_or(MemError)?;
                if a < self.lo || e > self.hi {
                    return Err(MemError);
                }
                Ok(a)
            }
        }
        impl StackMemory for RawMem {
            fn write(&mut self, addr: u64, data: &[u8]) -> Result<(), MemError> {
                let a = self.span(addr, data.len())?;
                for (i, b) in data.iter().enumerate() {
                    // SAFETY: inside this CPU's pool (checked), identity mapped, exclusively owned.
                    unsafe { core::ptr::write_volatile((a + i) as *mut u8, *b) };
                }
                Ok(())
            }
            fn zero(&mut self, addr: u64, len: u64) -> Result<(), MemError> {
                let n = usize::try_from(len).map_err(|_| MemError)?;
                let a = self.span(addr, n)?;
                for i in 0..n {
                    // SAFETY: as in `write`.
                    unsafe { core::ptr::write_volatile((a + i) as *mut u8, 0) };
                }
                Ok(())
            }
        }

        static CLUSTER: Cluster<SLOTS, RawMem, CPUS> = Cluster::new();
        static GO: AtomicU32 = AtomicU32::new(0);
        static NCPU: AtomicU32 = AtomicU32::new(0);
        static TOTAL: AtomicU32 = AtomicU32::new(0);
        static DEADLINE_TSC: AtomicU64 = AtomicU64::new(0);

        static PROGRESS: [AtomicU32; MAX_WORKERS] = [const { AtomicU32::new(0) }; MAX_WORKERS];
        static CPU_MASK: [AtomicU32; MAX_WORKERS] = [const { AtomicU32::new(0) }; MAX_WORKERS];
        static IN_USE: [AtomicU32; MAX_WORKERS] = [const { AtomicU32::new(0) }; MAX_WORKERS];
        static PREEMPTED: [AtomicU32; MAX_WORKERS] = [const { AtomicU32::new(0) }; MAX_WORKERS];
        static DOUBLE_OWNER: AtomicU32 = AtomicU32::new(0);
        static FPU_BAD: AtomicU32 = AtomicU32::new(0);
        static STACK_BAD: AtomicU32 = AtomicU32::new(0);
        static SWITCH_ERR: AtomicU32 = AtomicU32::new(0);
        static DONE: AtomicU32 = AtomicU32::new(0);
        static WAITER_WOKE: AtomicU32 = AtomicU32::new(0);
        static WAKE_REMOTE: AtomicU32 = AtomicU32::new(0);
        static WAITER: SpinLock<Option<GHandle>> = SpinLock::new(None);

        // -- hooks handed to the dispatcher ---------------------------------------------------
        fn h_cpu() -> usize {
            cpu_local::current_id() as usize
        }
        fn h_disable() {
            let _ = crate::smp::preempt::disable();
        }
        fn h_enable() {
            let _ = crate::smp::preempt::enable();
        }
        unsafe fn h_fpu_init(p: *mut u8) {
            // SAFETY: `p` is a 64-byte aligned FpuArea inside the locked kernel.
            unsafe { core::ptr::write(p as *mut fpu::FpuState, fpu::FpuState::reset_image()) };
        }
        unsafe fn h_fpu_switch(prev: *mut u8, next: *const u8) {
            // SAFETY: both are FpuAreas of the same kernel; IF=0 on this CPU.
            let r = unsafe {
                fpu::switch(
                    &mut *(prev as *mut fpu::FpuState),
                    &*(next as *const fpu::FpuState),
                )
            };
            if r.is_err() {
                SWITCH_ERR.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn h_kick(cpu: usize) {
            let _ = ipi::send(&mut HwSender, IpiKind::Reschedule, cpu as u32);
        }
        fn h_switch_thread(
            _thread: crate::thread::Handle,
            _stack_top: u64,
            _address_space: crate::thread::AddressSpaceId,
        ) {
            // The K4 scheduler test runs kernel threads only; K3 installs the process CR3/TSS hook.
        }
        fn h_switch_complete(_previous: Option<crate::thread::Handle>) {
            // K4 scheduler workers have no D5 process table to notify.
        }
        static HOOKS: CpuHooks = CpuHooks {
            cpu_id: h_cpu,
            irq_save: crate::smp::preempt::irq_save,
            irq_restore: crate::smp::preempt::irq_restore,
            preempt_disable: h_disable,
            preempt_enable: h_enable,
            fpu_init: h_fpu_init,
            fpu_switch: h_fpu_switch,
            set_resched: crate::smp::preempt::set_need_resched,
            take_resched: crate::smp::preempt::take_need_resched,
            kick_cpu: h_kick,
            switch_thread: h_switch_thread,
            switch_complete: h_switch_complete,
        };

        fn local() -> &'static dispatch::KernelSlot<SLOTS, RawMem> {
            match CLUSTER.local() {
                Some(s) => s,
                None => die("scheduler: no kernel for this CPU"),
            }
        }
        fn sched_tick() {
            if let Some(s) = CLUSTER.local() {
                if s.is_installed() {
                    dispatch::tick(s);
                }
            }
        }
        fn chk<T, E>(r: Result<T, E>, what: &str) -> T {
            match r {
                Ok(v) => v,
                Err(_) => die(what),
            }
        }
        fn entry(f: extern "sysv64" fn(u64) -> i32) -> u64 {
            f as *const () as usize as u64
        }

        extern "sysv64" fn first_run() {
            chk(
                local().with(|k| k.complete_switch()),
                "scheduler complete_switch",
            );
            // A new thread starts with IF=0 (RFLAGS is not part of the frame).
            // SAFETY: the dispatcher state for this switch is complete; locks are not held.
            unsafe { asm!("sti", options(nomem, nostack)) };
        }
        extern "sysv64" fn exit_hook(status: i32) -> ! {
            crate::smp::preempt::irq_save();
            // SAFETY: IF=0, kernel static, no lock held; hooks installed.
            unsafe {
                dispatch::exit_current_with(local(), status, |k| {
                    // Still on the dying thread's stack: reclamation is the idle thread's job.
                    if let Some(me) = k.sched().current() {
                        let _ = k.destroy(me);
                    }
                })
            }
        }

        fn irq_off<R>(f: impl FnOnce() -> R) -> R {
            let was = crate::smp::preempt::irq_save();
            let r = f();
            crate::smp::preempt::irq_restore(was);
            r
        }
        fn yield_here() {
            // SAFETY: IF cleared by `irq_off`; static per-CPU kernel.
            chk(
                irq_off(|| unsafe { dispatch::yield_now(local()) }),
                "scheduler yield",
            );
        }
        fn preempt_here() -> bool {
            // SAFETY: as above.
            chk(
                irq_off(|| unsafe { dispatch::preempt_point(local()) }),
                "scheduler preempt point",
            )
        }

        // -- worker threads -------------------------------------------------------------------
        // xmm8-xmm15 are used as the per-thread canary: this kernel's own compiled code does not
        // allocate them in these paths, so a mismatch means a lost or leaked FPU image. (The build
        // is not SSE-free, so xmm0-7 may legitimately be clobbered by any call.)
        unsafe fn load_xmm(p: &[u64; 16]) {
            // SAFETY: register loads from a local array.
            unsafe {
                asm!(
                    "movdqu xmm8, [{p}]", "movdqu xmm9, [{p}+16]", "movdqu xmm10, [{p}+32]", "movdqu xmm11, [{p}+48]",
                    "movdqu xmm12, [{p}+64]", "movdqu xmm13, [{p}+80]", "movdqu xmm14, [{p}+96]", "movdqu xmm15, [{p}+112]",
                    p = in(reg) p.as_ptr(),
                    out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _,
                    out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
                    options(nostack),
                )
            };
        }
        unsafe fn read_xmm(o: &mut [u64; 16]) {
            // SAFETY: as above.
            unsafe {
                asm!(
                    "movdqu [{o}], xmm8", "movdqu [{o}+16], xmm9", "movdqu [{o}+32], xmm10", "movdqu [{o}+48], xmm11",
                    "movdqu [{o}+64], xmm12", "movdqu [{o}+80], xmm13", "movdqu [{o}+96], xmm14", "movdqu [{o}+112], xmm15",
                    o = in(reg) o.as_mut_ptr(),
                    options(nostack),
                )
            };
        }
        fn pattern(w: usize, round: u32) -> [u64; 16] {
            core::array::from_fn(|i| {
                0x5EED_0000_0000_0000 ^ (w as u64) << 40 ^ (round as u64) << 16 ^ i as u64
            })
        }

        extern "sysv64" fn worker(arg: u64) -> i32 {
            let w = arg as usize;
            let mut vars = [0u64; 24];
            for (i, v) in vars.iter_mut().enumerate() {
                *v = (w as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ i as u64;
            }
            let sum = |l: &[u64; 24]| l.iter().fold(0u64, |a, b| a.rotate_left(5) ^ b);
            let want_sum = sum(&vars);
            for round in 0..ROUNDS {
                // Start of a slice: this thread must be running nowhere else.
                if IN_USE[w].swap(1, Ordering::SeqCst) != 0 {
                    DOUBLE_OWNER.fetch_add(1, Ordering::SeqCst);
                }
                CPU_MASK[w].fetch_or(1 << cpu_local::current_id(), Ordering::SeqCst);
                let pat = pattern(w, round);
                // SAFETY: plain register loads.
                unsafe { load_xmm(&pat) };
                let mut burn = 0u64;
                if round % 2 == 0 {
                    // Explicit switch with live xmm state.
                    IN_USE[w].store(0, Ordering::SeqCst);
                    yield_here();
                } else {
                    // Run until this CPU's timer asks for a switch (slice expiry), bounded.
                    let t0 = timer::now_tsc();
                    let limit = timer::us_to_tsc(200_000).unwrap_or(u64::MAX);
                    while !cpu_local::current().need_resched.load(Ordering::Acquire) {
                        burn += 1;
                        core::hint::spin_loop();
                        if timer::now_tsc().wrapping_sub(t0) > limit {
                            break;
                        }
                    }
                    IN_USE[w].store(0, Ordering::SeqCst);
                    if preempt_here() {
                        PREEMPTED[w].fetch_add(1, Ordering::SeqCst);
                    }
                }
                let _ = burn;
                let mut got = [0u64; 16];
                // SAFETY: plain register stores.
                unsafe { read_xmm(&mut got) };
                if got != pat {
                    if FPU_BAD.fetch_add(1, Ordering::SeqCst) == 0 {
                        slog!(
                            "EUK: SMP sched fpu mismatch w={} round={} cpu={} got0={:#x} want0={:#x} got1={:#x}",
                            w,
                            round,
                            cpu_local::current_id(),
                            got[0],
                            pat[0],
                            got[2]
                        );
                    }
                }
                if sum(&vars) != want_sum {
                    STACK_BAD.fetch_add(1, Ordering::SeqCst);
                }
                PROGRESS[w].fetch_add(1, Ordering::SeqCst);
                if round == 3 && w % 2 == 0 {
                    // Timer-driven wake-up on this CPU's own scheduler.
                    // SAFETY: IF cleared inside `irq_off`.
                    chk(
                        irq_off(|| unsafe { dispatch::sleep_current(local(), 2) }),
                        "scheduler sleep",
                    );
                }
            }
            IN_USE[w].store(0, Ordering::SeqCst);
            DONE.fetch_add(1, Ordering::SeqCst);
            0
        }

        extern "sysv64" fn waiter(_: u64) -> i32 {
            // SAFETY: IF cleared inside `irq_off`.
            let _ = chk(
                irq_off(|| unsafe { dispatch::block_current(local(), BlockReason::Event(7)) }),
                "waiter block",
            );
            WAITER_WOKE.store(1 + cpu_local::current_id(), Ordering::SeqCst);
            DONE.fetch_add(1, Ordering::SeqCst);
            0
        }

        extern "sysv64" fn waker(_: u64) -> i32 {
            for _ in 0..6 {
                yield_here();
            }
            let target = match *WAITER.lock() {
                Some(g) => g,
                None => die("scheduler: waiter handle missing"),
            };
            let remote = target.cpu != cpu_local::current_id() as usize;
            // Keep waking until the waiter ran, so a wake that raced ahead of the block is retried.
            let t0 = timer::now_tsc();
            let limit = timer::us_to_tsc(5_000_000).unwrap_or(u64::MAX);
            while WAITER_WOKE.load(Ordering::SeqCst) == 0 {
                let wake_result = {
                    #[cfg(euk_k4_smp)]
                    {
                        crate::k4::per_cpu_scheduler::wake_owned(&CLUSTER, target)
                    }
                    #[cfg(not(euk_k4_smp))]
                    {
                        CLUSTER.wake(target)
                    }
                };
                if let Ok(crate::sched::WakeOutcome::Woken) = wake_result {
                    if remote {
                        WAKE_REMOTE.fetch_add(1, Ordering::SeqCst);
                    }
                }
                yield_here();
                if timer::now_tsc().wrapping_sub(t0) > limit {
                    die("scheduler: waiter never woke");
                }
            }
            DONE.fetch_add(1, Ordering::SeqCst);
            0
        }

        extern "sysv64" fn idle(_: u64) -> i32 {
            let me = cpu_local::current_id();
            loop {
                local().with(|k| k.reap_terminated(|_, _| {}));
                if me == 0 {
                    check_finished();
                }
                // IF=0 across the check and the halt so a wake-up cannot slip in between.
                // SAFETY: ring 0.
                unsafe { asm!("cli", options(nomem, nostack)) };
                // SAFETY: IF=0 on this CPU.
                let switched = chk(
                    unsafe { dispatch::preempt_point(local()) },
                    "idle preempt point",
                );
                if !switched {
                    // SAFETY: `sti; hlt` is atomic with respect to interrupt delivery.
                    unsafe { asm!("sti", "hlt", options(nomem, nostack)) };
                } else {
                    // SAFETY: ring 0.
                    unsafe { asm!("sti", options(nomem, nostack)) };
                }
            }
        }

        fn check_finished() {
            if timer::now_tsc() > DEADLINE_TSC.load(Ordering::Acquire) {
                slog!(
                    "EUK: SMP sched timeout done={}/{} woke={} err={}",
                    DONE.load(Ordering::SeqCst),
                    TOTAL.load(Ordering::SeqCst),
                    WAITER_WOKE.load(Ordering::SeqCst),
                    SWITCH_ERR.load(Ordering::SeqCst)
                );
                die("scheduler test timed out");
            }
            if DONE.load(Ordering::SeqCst) < TOTAL.load(Ordering::SeqCst) {
                return;
            }
            let n = NCPU.load(Ordering::Acquire) as usize;
            let workers = 2 * n;
            let mut cpus_used = 0u32;
            let mut preempted = 0u32;
            for w in 0..workers {
                let m = CPU_MASK[w].load(Ordering::SeqCst);
                if m.count_ones() != 1 {
                    slog!("EUK: SMP sched worker {} ran on cpu mask {:#x}", w, m);
                    die("a started thread ran on more than one CPU");
                }
                cpus_used |= m;
                preempted += PREEMPTED[w].load(Ordering::SeqCst);
                if PROGRESS[w].load(Ordering::SeqCst) != ROUNDS {
                    die("a worker lost progress");
                }
                slog!(
                    "EUK: SMP sched worker {} cpu={} rounds={} preempted={}",
                    w,
                    m.trailing_zeros(),
                    ROUNDS,
                    PREEMPTED[w].load(Ordering::SeqCst)
                );
            }
            if cpus_used.count_ones() as usize != n {
                slog!("EUK: SMP sched cpu usage mask {:#x}", cpus_used);
                die("workers did not run on every CPU");
            }
            if DOUBLE_OWNER.load(Ordering::SeqCst) != 0 {
                die("a thread ran on two CPUs at once");
            }
            if FPU_BAD.load(Ordering::SeqCst) != 0 {
                die("FPU/SSE state leaked or was lost across a switch");
            }
            if STACK_BAD.load(Ordering::SeqCst) != 0 {
                die("thread stack state corrupted across a switch");
            }
            if SWITCH_ERR.load(Ordering::SeqCst) != 0 {
                die("FPU switch error");
            }
            if n >= 2
                && (WAITER_WOKE.load(Ordering::SeqCst) != 2
                    || WAKE_REMOTE.load(Ordering::SeqCst) == 0)
            {
                die("remote wake did not reach the waiter on CPU 1");
            }
            if preempted == 0 {
                die("no timer-driven preemption observed");
            }
            for c in 0..n {
                let ok = CLUSTER.slot(c).is_some_and(|s| {
                    s.with(|k| k.check_accounting().is_ok() && k.sched().check_invariants().is_ok())
                });
                if !ok {
                    die("per-CPU scheduler accounting inconsistent");
                }
                let (sw, live) = CLUSTER.slot(c).map_or((0, 0), |s| {
                    s.with(|k| (k.switch_count(), k.sched().live_threads()))
                });
                slog!("EUK: SMP sched cpu={} switches={} live={}", c, sw, live);
            }
            slog!(
                "EUK: SMP sched ok cpus={} workers={} preempted={} remote-wakes={} fpu-leaks=0 double-owner=0",
                n,
                workers,
                preempted,
                WAKE_REMOTE.load(Ordering::SeqCst)
            );
            serial("EUK BOOT_OK\n");
            finish(true)
        }

        /// What an AP does once the scheduler test is armed.
        pub fn armed() -> bool {
            GO.load(Ordering::Acquire) != 0
        }

        /// Abandons the caller's bootstrap context and starts scheduling on this CPU.
        pub fn enter() -> ! {
            // SAFETY: IF is clear until the first thread runs; kernel installed before GO.
            unsafe { asm!("cli", options(nomem, nostack)) };
            // SAFETY: IF=0, hooks installed, this CPU's kernel installed.
            let _ = unsafe { dispatch::reschedule(local()) };
            die("scheduler bootstrap context resumed")
        }

        pub fn run(n_online: usize, map_limit: u64) -> ! {
            let n = n_online.min(CPUS);
            NCPU.store(n as u32, Ordering::Release);
            if !dispatch::install_hooks(&HOOKS) {
                die("dispatcher hooks already installed");
            }
            switch::install_hooks(first_run, exit_hook);
            let text_start = core::ptr::addr_of!(__text_start) as usize as u64;
            let text_end = core::ptr::addr_of!(__text_end) as usize as u64;
            for c in 0..n {
                // Only the address is taken; the pool is used solely through RawMem.
                let lo =
                    core::ptr::addr_of_mut!(POOLS) as usize + c * core::mem::size_of::<PoolMem>();
                let pool = chk(
                    StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, map_limit),
                    "stack pool",
                );
                let cfg = Config {
                    text_start,
                    text_end,
                    trampoline: switch::trampoline_address(),
                };
                let k = chk(
                    dispatch::Kernel::new(
                        cfg,
                        pool,
                        RawMem {
                            lo,
                            hi: lo + POOL_BYTES,
                        },
                    ),
                    "kernel init",
                );
                chk(CLUSTER.install(c, k), "cluster install");
                chk(
                    CLUSTER.slot(c).map_or(Err(()), |s| {
                        s.with(|k| k.create_idle(entry(idle), 0)).map_err(|_| ())
                    }),
                    "create idle",
                );
            }
            let prio = chk(Priority::new(4), "priority");
            // All workers start on CPU 0 ...
            for w in 0..2 * n {
                chk(
                    CLUSTER.create_on(
                        0,
                        ThreadParams {
                            entry: entry(worker),
                            arg: w as u64,
                            priority: prio,
                        },
                    ),
                    "create worker",
                );
            }
            // ... then never-run threads are migrated until the load is balanced.
            #[cfg(euk_k4_smp)]
            let mask = crate::k4::per_cpu_scheduler::online_mask() & ((1u64 << CPUS) - 1);
            #[cfg(not(euk_k4_smp))]
            let mask = (1u64 << n) - 1;
            if mask.count_ones() as usize != n {
                die("scheduler online mask does not match started CPUs");
            }
            #[cfg(euk_k4_smp)]
            let moved = chk(
                crate::k4::per_cpu_scheduler::rebalance_unstarted(&CLUSTER, mask, 64),
                "K4 rebalance",
            );
            #[cfg(not(euk_k4_smp))]
            let moved = {
                let mut count = 0;
                for _ in 0..64 {
                    if !chk(CLUSTER.rebalance(mask), "rebalance") {
                        break;
                    }
                    count += 1;
                }
                count
            };
            let loads: [usize; CPUS] = core::array::from_fn(|c| CLUSTER.load(c).unwrap_or(0));
            slog!(
                "EUK: SMP sched placement moved={} loads={:?}",
                moved,
                &loads[..n]
            );
            if moved != 2 * n - 2 || loads[..n].iter().any(|&l| l != 2) {
                die("migration did not balance the workers");
            }
            let mut total = 2 * n as u32;
            if n >= 2 {
                let g = chk(
                    CLUSTER.create_on(
                        1,
                        ThreadParams {
                            entry: entry(waiter),
                            arg: WAITER_ARG,
                            priority: prio,
                        },
                    ),
                    "create waiter",
                );
                *WAITER.lock() = Some(g);
                let waker_params = ThreadParams {
                    entry: entry(waker),
                    arg: WAKER_ARG,
                    priority: prio,
                };
                #[cfg(euk_k4_smp)]
                let waker_handle = chk(
                    crate::k4::per_cpu_scheduler::create_balanced(&CLUSTER, mask, waker_params),
                    "K4 balanced waker placement",
                );
                #[cfg(not(euk_k4_smp))]
                let waker_handle = chk(CLUSTER.create_on(0, waker_params), "create waker");
                if waker_handle.cpu != 0 {
                    die("least-loaded placement tie-break did not select CPU 0");
                }
                total += 2;
            }
            TOTAL.store(total, Ordering::Release);
            let limit = timer::us_to_tsc(40_000_000).unwrap_or(u64::MAX);
            DEADLINE_TSC.store(timer::now_tsc().saturating_add(limit), Ordering::Release);
            timer::set_tick_hook(sched_tick);
            slog!("EUK: SMP sched starting cpus={} threads={}", n, total);
            GO.store(1, Ordering::Release);
            for c in 1..n as u32 {
                let _ = ipi::send(&mut HwSender, IpiKind::Reschedule, c);
            }
            enter()
        }
    }

    // ---- TLB shootdown on real page tables --------------------------------------------------
    const TEST_VA: u64 = 0x3FE0_0000; // last 2 MiB page of the identity GiB (beyond RAM, unused)
    const PHYS_A: u64 = 0x0600_0000;
    const PHYS_B: u64 = 0x0620_0000;
    static PROBE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

    fn probe(_: usize) {
        // SAFETY: TEST_VA is mapped by `shootdown_test` for the whole test.
        let v = unsafe { core::ptr::read_volatile(TEST_VA as *const u64) };
        PROBE[cpu_local::current_id() as usize].store(v, Ordering::SeqCst);
    }

    fn pde() -> *mut u64 {
        let cr3: u64;
        // SAFETY: reading CR3.
        unsafe { asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags)) };
        // SAFETY: bootstrap tables are identity mapped; pml4[0] -> pdpt[0] -> pd.
        unsafe {
            let pml4 = (cr3 & !0xFFF) as *const u64;
            let pdpt = (core::ptr::read_volatile(pml4) & !0xFFF) as *const u64;
            let pd = (core::ptr::read_volatile(pdpt) & !0xFFF) as *mut u64;
            pd.add(511)
        }
    }

    fn shootdown_test(n: usize) {
        let ap_list = || online_aps(n);
        // SAFETY: two 2 MiB frames inside the 128 MiB RAM above the kernel and the early
        // allocator's pages; nothing else uses them.
        unsafe {
            core::ptr::write_volatile(PHYS_A as *mut u64, 0xAAAA_AAAA_AAAA_AAAA);
            core::ptr::write_volatile(PHYS_B as *mut u64, 0xBBBB_BBBB_BBBB_BBBB);
            core::ptr::write_volatile(pde(), PHYS_A | 0x83);
            asm!("invlpg [{}]", in(reg) TEST_VA, options(nostack, preserves_flags));
        }
        probe(0);
        for c in ap_list() {
            if ipi::call_on(&mut HwSender, c, probe, 0, SPIN).is_err() {
                die("shootdown probe call");
            }
        }
        if !(0..n)
            .filter(|&c| c == 0 || ap_list().any(|a| a as usize == c))
            .all(|c| PROBE[c].load(Ordering::SeqCst) == 0xAAAA_AAAA_AAAA_AAAA)
        {
            die("shootdown setup: translation A not seen");
        }
        // Retarget the page without any invalidation, then look again: remote CPUs still hold
        // the old translation in their TLBs.
        // SAFETY: pde() points at the live PD entry for TEST_VA.
        unsafe { core::ptr::write_volatile(pde(), PHYS_B | 0x83) };
        for c in ap_list() {
            let _ = ipi::call_on(&mut HwSender, c, probe, 0, SPIN);
        }
        let stale = ap_list()
            .filter(|&c| PROBE[c as usize].load(Ordering::SeqCst) == 0xAAAA_AAAA_AAAA_AAAA)
            .count();
        let targets = ap_list().fold(0u64, |m, c| m | 1 << c);
        let t0 = timer::now_tsc();
        if crate::smp::shootdown::shootdown(crate::smp::shootdown::Request::Page(TEST_VA), targets)
            .is_err()
        {
            die("TLB shootdown failed");
        }
        let us = timer::tsc_to_us(timer::now_tsc().wrapping_sub(t0)).unwrap_or(0);
        probe(0);
        for c in ap_list() {
            if ipi::call_on(&mut HwSender, c, probe, 0, SPIN).is_err() {
                die("shootdown verify call");
            }
        }
        let fresh = (0..n)
            .filter(|&c| c == 0 || ap_list().any(|a| a as usize == c))
            .all(|c| PROBE[c].load(Ordering::SeqCst) == 0xBBBB_BBBB_BBBB_BBBB);
        if !fresh {
            die("stale translation survived the shootdown");
        }
        let sd = &crate::smp::shootdown::SHOOTDOWN;
        slog!(
            "EUK: SMP tlb shootdown ok targets={} stale-before={} remote-flushes={} us={}",
            ap_list().count(),
            stale,
            sd.remote_flushes.load(Ordering::Relaxed),
            us
        );
    }

    // ---- FPU transparency of interrupts ---------------------------------------------------
    fn fpu_isr_test() {
        let pattern: [[u8; 16]; 8] = core::array::from_fn(|i| [0x10 + i as u8; 16]);
        let mut out = [[0u8; 16]; 8];
        let ticks = &cpu_local::current().timer_ticks as *const AtomicU64 as u64;
        let target = cpu_local::current().timer_ticks.load(Ordering::Acquire) + 40;
        // One asm block: no compiler-generated SSE can run between load and store. The timer
        // interrupts that arrive in the loop run Rust handlers; the entry.S wrapper must put
        // every xmm register back.
        // SAFETY: pure register/memory moves on local arrays; interrupts are enabled (sti above).
        unsafe {
            asm!(
                "movdqu xmm0, [{p}]", "movdqu xmm1, [{p}+16]", "movdqu xmm2, [{p}+32]", "movdqu xmm3, [{p}+48]",
                "movdqu xmm4, [{p}+64]", "movdqu xmm5, [{p}+80]", "movdqu xmm6, [{p}+96]", "movdqu xmm7, [{p}+112]",
                "2:", "pause", "cmp qword ptr [{t}], {tgt}", "jb 2b",
                "movdqu [{o}], xmm0", "movdqu [{o}+16], xmm1", "movdqu [{o}+32], xmm2", "movdqu [{o}+48], xmm3",
                "movdqu [{o}+64], xmm4", "movdqu [{o}+80], xmm5", "movdqu [{o}+96], xmm6", "movdqu [{o}+112], xmm7",
                p = in(reg) pattern.as_ptr(), o = in(reg) out.as_mut_ptr(), t = in(reg) ticks, tgt = in(reg) target,
                out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _,
                out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _,
                options(nostack),
            );
        }
        if out != pattern {
            die("an interrupt clobbered SSE state");
        }
        slog!("EUK: SMP fpu isr-transparent ok (40 ticks with xmm0-7 live)");
    }
}

// G5 process isolation and syscall security; compiled only by the explicit --g5 build.
#[cfg(euk_g5)]
#[allow(dead_code)]
mod g5;

// ---- U2: H2-backed high-half activation glue ----
#[cfg(euk_high_half)]
mod hh {
    use super::*;
    use crate::h2::H2Memory;
    use crate::u2::{
        boot_adapter::{KernelFrames, live},
        layout,
    };

    unsafe extern "C" {
        static __hh_text_start: u8;
        static __hh_rodata_start: u8;
        static __hh_guard_start: u8;
    }

    static mut HH_DATA: [u8; 64] = [0x90; 64];

    fn text(value: &str) {
        serial(value);
    }

    pub fn hex(value: u64) {
        serial("0x");
        let mut started = false;
        for shift in (0..16).rev() {
            let nibble = ((value >> (shift * 4)) & 0xf) as u8;
            if nibble != 0 || started || shift == 0 {
                started = true;
                let byte = if nibble < 10 {
                    b'0' + nibble
                } else {
                    b'a' + nibble - 10
                };
                let buf = [byte];
                if let Ok(value) = core::str::from_utf8(&buf) {
                    serial(value);
                }
            }
        }
    }

    pub fn dec(mut value: u64) {
        let mut buf = [0u8; 20];
        let mut index = buf.len();
        loop {
            index -= 1;
            buf[index] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        if let Ok(value) = core::str::from_utf8(&buf[index..]) {
            serial(value);
        }
    }

    #[inline(never)]
    pub fn activate<const N: usize>(
        frames: &mut frame_alloc::FrameAllocator<64, 64>,
        regions: &[Region],
        probe_page: u64,
        boot_info: u64,
        map_address: u64,
        map_length: u64,
        smp_madt: Option<acpi::madt::Madt>,
    ) -> ! {
        // H2 owns the leases; every page-table frame is backed by an H1 FrameToken.
        // Keep both locals alive for the entire lifetime of the active CR3.
        let mut ownership = H2Memory::<64, 64, N>::new(frames);
        let mut adapter = KernelFrames::new(&mut ownership);

        let hooks = live::Hooks { text, hex, dec };

        // The high-half U2 configuration is Multiboot-only and BSP-only.
        let usable = regions
            .iter()
            .filter(|region| region.kind == 1)
            .filter_map(|region| {
                let end = region.end.min(MAP_LIMIT as u64);
                range::PhysRange::new(region.start, end).ok()
            });

        // SAFETY: U2 validates IF=0, BSP-only operation, the bootstrap tables,
        // the current code/stack mappings, and the new root before switching CR3.
        let outcome = match unsafe { live::activate(&mut adapter, usable, 1, &hooks) } {
            Ok(outcome) => outcome,
            Err(error) => {
                serial("EUK: U2 activation refused: ");
                serial(error.as_str());
                serial("\n");

                // live::activate already attempts rollback. Retry releasing any
                // remaining table leases; never discard the H2 owner on failure.
                if adapter.release_all().is_err() {
                    serial("EUK: U2 table lease release still pending; retaining H2 owner\n");
                }
                fail("U2 high-half activation");
            }
        };

        serial("EUK: U2 CR3 switched root=");
        hex(outcome.root);
        serial("\nEUK: U2 active state verified\n");

        let rip = activate::<N> as usize as u64;
        let rsp: u64;
        // SAFETY: reads the current stack pointer only.
        unsafe {
            asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags));
        }

        serial("EUK: U2 high-half rip=");
        hex(rip);
        serial(" rsp=");
        hex(rsp);
        serial("\n");

        if rip < layout::KERNEL_IMAGE_BASE || rsp < layout::KERNEL_IMAGE_BASE {
            fail("U2 not executing in the high half");
        }

        // Verify writable kernel data through the active high-half mapping.
        // SAFETY: this private static is used only by this BSP boot path.
        unsafe {
            let data = core::ptr::addr_of_mut!(HH_DATA) as *mut u8;
            data.write_volatile(0xA5);
            if data.read_volatile() != 0xA5 {
                fail("U2 data probe");
            }
        }

        // Verify the direct-map alias using the early allocator probe page.
        let direct_address = match layout::DIRECT_MAP_BASE.checked_add(probe_page) {
            Some(address) => address,
            None => fail("U2 direct-map address overflow"),
        };
        let direct = direct_address as *mut u8;
        let low = probe_page as *const u8;

        // SAFETY: probe_page is reserved by the early allocator, is not handed
        // to H1, and remains inside the usable direct-mapped physical range.
        unsafe {
            direct.write_volatile(0x5A);
            if low.read_volatile() != 0x5A {
                fail("U2 direct-map probe");
            }
        }

        serial("EUK: U2 probes ok (data, stack, direct-map, serial)\n");
        #[cfg(euk_vm_selftest)]
        crate::vm_selftest::run_active(&mut adapter, outcome.root, MAP_LIMIT as u64);
        #[cfg(euk_u4)]
        super::u4_run(outcome.root);

        // U2 verified the uncached APIC MMIO leaf in the active root; do not dereference
        // the bootstrap page-directory alias after the high-half transition.
        #[cfg(euk_smp)]
        super::smp::local_apic::mark_u2_window_ready();

        // The high-half U4 runtime has now loaded the shared IDT and verified its handlers.
        // Start APs only after that point so the BSP can safely capture and publish its IDTR.
        #[cfg(euk_smp)]
        super::smp_boot::run(
            smp_madt.unwrap_or_else(|| fail("SMP MADT cache missing")),
            regions,
            boot_info,
            map_address,
            map_length,
        );

        #[cfg(euk_u3)]
        super::u3_run(&mut adapter, outcome.root);

        // U4 has now loaded the high-half GDT/TSS/IDT. Only now may a high-half build
        // initialize the shared PIC controller and exercise the legacy timer interrupt.
        #[cfg(all(euk_irq, euk_high_half, euk_u4))]
        irq_selftest();

        #[cfg(euk_k3_runtime)]
        super::k3::runtime::run(&mut adapter, outcome.root);

        fault_probe();

        // Do not shut down H2 or release page-table leases. The active CR3
        // depends on them. Both ownership and adapter remain in this scope.
        let _ = outcome;
        finish(true)
    }

    #[inline(never)]
    fn fault_probe() {
        #[cfg(euk_hh_fault_text_write)]
        {
            serial("EUK: U2 fault probe text_write\n");
            // SAFETY: intentional write to read-only text for fault testing.
            unsafe {
                (core::ptr::addr_of!(__hh_text_start) as *mut u8).write_volatile(0);
            }
        }

        #[cfg(euk_hh_fault_rodata_write)]
        {
            serial("EUK: U2 fault probe rodata_write\n");
            // SAFETY: intentional write to read-only rodata for fault testing.
            unsafe {
                (core::ptr::addr_of!(__hh_rodata_start) as *mut u8).write_volatile(0);
            }
        }

        #[cfg(euk_hh_fault_data_exec)]
        {
            serial("EUK: U2 fault probe data_exec\n");
            // SAFETY: intentional execution from NX data for fault testing.
            unsafe {
                let function: extern "C" fn() =
                    core::mem::transmute(core::ptr::addr_of_mut!(HH_DATA) as usize);
                function();
            }
        }

        #[cfg(euk_hh_fault_stack_guard)]
        {
            serial("EUK: U2 fault probe stack_guard\n");
            // SAFETY: intentional write to the unmapped stack guard for fault testing.
            unsafe {
                (core::ptr::addr_of!(__hh_guard_start) as *mut u8).write_volatile(0);
            }
        }

        #[cfg(any(
            euk_hh_fault_text_write,
            euk_hh_fault_rodata_write,
            euk_hh_fault_data_exec,
            euk_hh_fault_stack_guard
        ))]
        fail("U2 fault probe did not fault");
    }
}

// ---- U3: guarded kernel stacks (cfg euk_u3 only) ----
#[cfg(euk_u3)]
static U3_RSP_SEEN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
#[cfg(euk_u3)]
static U3_PROBE_SUM: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Runs on a U3 stack: records RSP and touches two pages of stack so the mapping is exercised.
#[cfg(euk_u3)]
extern "C" fn u3_probe() {
    let rsp: u64;
    // SAFETY: reads RSP only.
    unsafe {
        asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags));
    }
    U3_RSP_SEEN.store(rsp, core::sync::atomic::Ordering::SeqCst);
    let mut buf = [0u8; 6144];
    let mut sum = 0u64;
    for (i, b) in buf.iter_mut().enumerate() {
        // SAFETY: volatile write to our own stack frame.
        unsafe { (b as *mut u8).write_volatile((i % 251) as u8) };
    }
    for b in buf.iter() {
        // SAFETY: volatile read of our own stack frame.
        sum += unsafe { (b as *const u8).read_volatile() } as u64;
    }
    U3_PROBE_SUM.store(sum, core::sync::atomic::Ordering::SeqCst);
}

/// Recurses until the stack overflows into the unmapped guard page (fault-test builds only).
#[cfg(all(euk_u3, euk_hh_fault_u3_overflow))]
#[inline(never)]
extern "C" fn u3_overflow() {
    let mut buf = [0u8; 512];
    core::hint::black_box(&mut buf);
    u3_overflow();
    core::hint::black_box(&buf);
}

#[cfg(euk_u3)]
#[inline(never)]
fn u3_run<const N: usize>(
    frames: &mut u2::boot_adapter::KernelFrames<'_, '_, 64, 64, N>,
    root: u64,
) {
    use core::sync::atomic::Ordering;
    use u3::{Geometry, StackVm, hw};
    let text = |s: &str| serial(s);
    let geometry = match Geometry::new(16384, 4) {
        Ok(g) => g,
        Err(_) => fail("U3 geometry"),
    };
    let mut vm = match StackVm::new(
        hw::DirectPhys,
        u2::tlb::HwTlb,
        root,
        geometry,
        frames,
        u2::layout::DIRECT_MAP_LIMIT,
    ) {
        Ok(vm) => vm,
        Err(_) => fail("U3 stack vm init"),
    };
    text("EUK: U3 stack vm ready slots=4 stack=16384 window=");
    hh::hex(geometry.base());
    text("\n");
    if vm.audit().is_err() {
        fail("U3 initial audit");
    }
    let mut a = match vm.create() {
        Ok(s) => s,
        Err(_) => fail("U3 create a"),
    };
    let mut b = match vm.create() {
        Ok(s) => s,
        Err(_) => fail("U3 create b"),
    };
    for (name, s) in [("a", &a), ("b", &b)] {
        text("EUK: U3 stack ");
        text(name);
        text(" base=");
        hh::hex(s.base());
        text(" top=");
        hh::hex(s.top());
        text(" guard=");
        hh::hex(s.guard_base());
        text("\n");
    }
    if vm.audit().is_err() {
        fail("U3 audit after create");
    }
    // Distinct, writable memory behind each stack.
    // SAFETY: both ranges were just mapped RW by U3 and are exclusively owned by it.
    unsafe {
        ((a.top() - 8) as *mut u64).write_volatile(0xA11CE);
        ((b.top() - 8) as *mut u64).write_volatile(0xB0B);
        if ((a.top() - 8) as *const u64).read_volatile() != 0xA11CE
            || ((b.top() - 8) as *const u64).read_volatile() != 0xB0B
        {
            fail("U3 stack memory probe");
        }
    }
    #[cfg(euk_hh_fault_u3_overflow)]
    {
        text("EUK: U3 fault probe u3_overflow guard=");
        hh::hex(a.guard_base());
        text("\n");
        // SAFETY: a.top() is the aligned top of a mapped stack used by nothing else; the
        // function recurses until it faults on the unmapped guard page.
        unsafe { hw::run_on_stack(a.top(), u3_overflow) };
        fail("U3 overflow did not fault");
    }
    // SAFETY: a.top() is the aligned top of a mapped stack that nothing else uses.
    unsafe { hw::run_on_stack(a.top(), u3_probe) };
    let seen = U3_RSP_SEEN.load(Ordering::SeqCst);
    text("EUK: U3 executed on guarded stack rsp=");
    hh::hex(seen);
    text("\n");
    if seen <= a.base() || seen > a.top() || U3_PROBE_SUM.load(Ordering::SeqCst) == 0 {
        fail("U3 stack execution check");
    }
    if vm.destroy(&mut b).is_err() || vm.audit().is_err() {
        fail("U3 destroy b");
    }
    // The freed slot is reusable and starts unmapped.
    let mut c = match vm.create() {
        Ok(s) => s,
        Err(_) => fail("U3 recreate"),
    };
    if c.slot() != b.slot() || vm.audit().is_err() {
        fail("U3 slot reuse");
    }
    if vm.destroy(&mut a).is_err() || vm.destroy(&mut c).is_err() || vm.audit().is_err() {
        fail("U3 teardown");
    }
    if vm.destroy(&mut a).is_ok() {
        fail("U3 double destroy accepted");
    }
    if vm.in_use() != 0 || vm.pending() != 0 {
        fail("U3 leak");
    }
    text("EUK: U3 guards unmapped, stacks released, audits ok tables=");
    hh::dec(vm.table_frames() as u64);
    text("\nEUK: U3 selftest ok\n");
}

// ---- U4: trap and fault readiness (cfg euk_u4 only) ----
#[cfg(euk_u4)]
#[inline(never)]
fn u4_run(root: u64) {
    let geometry = match u3::Geometry::new(16384, 4) {
        Ok(g) => g,
        Err(_) => fail("U4 geometry"),
    };
    // SAFETY: called once from hh::activate: ring 0, IF=0, BSP only, `root` is the live U2 root.
    let summary = match unsafe { u4::runtime::init(root, Some(geometry)) } {
        Ok(s) => s,
        Err(e) => {
            serial("EUK: U4 preflight refused: ");
            serial(e.as_str());
            serial("\n");
            fail("U4 trap bring-up");
        }
    };
    serial("EUK: U4 preflight ok objects=");
    hh::dec(summary.objects as u64);
    serial(" pages=");
    hh::dec(summary.pages);
    serial(" handler-pages=");
    hh::dec(summary.handler_pages);
    serial("\nEUK: U4 IDT/GDT/TSS loaded in the high half\n");
    // runtime::init has already completed the real #BP round-trip.
    serial("EUK: U4 breakpoint returned\n");
    u4_probe();
    u4::probes::touch();
    serial("EUK: U4 selftest ok\n");
}

#[cfg(euk_u4)]
#[inline(never)]
fn u4_probe() {
    #[cfg(euk_u4_probe_text_write)]
    {
        serial("EUK: U4 probe text_write\n");
        u4::probes::text_write();
    }
    #[cfg(euk_u4_probe_rodata_write)]
    {
        serial("EUK: U4 probe rodata_write\n");
        u4::probes::rodata_write();
    }
    #[cfg(euk_u4_probe_data_exec)]
    {
        serial("EUK: U4 probe data_exec\n");
        u4::probes::data_exec();
    }
    #[cfg(euk_u4_probe_null)]
    {
        serial("EUK: U4 probe null\n");
        u4::probes::null_deref();
    }
    #[cfg(euk_u4_probe_gp)]
    {
        serial("EUK: U4 probe gp\n");
        u4::probes::general_protection();
    }
    #[cfg(euk_u4_probe_boot_overflow)]
    {
        serial("EUK: U4 probe boot_overflow\n");
        u4::probes::boot_overflow();
    }
    #[cfg(any(
        euk_u4_probe_text_write,
        euk_u4_probe_rodata_write,
        euk_u4_probe_data_exec,
        euk_u4_probe_null,
        euk_u4_probe_gp,
        euk_u4_probe_boot_overflow
    ))]
    fail("U4 probe did not fault");
}

// GUARDIAN F5 and its A1/A2, B–F dependencies are compiled only by the
// explicit euk_guardian_f5 configuration. No module is invoked by default boot.
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_a2;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_b;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_c;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_d;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_e;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_f;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_f5;
// K6: compile-only integration acceptance gate; never changes boot sequencing.
#[cfg(euk_k6)]
#[allow(dead_code)]
mod k6;
// K3 integration facade over D5/G4/B3/D6/G5; compile-only and opt-in.
// It does not activate user mode or alter the default boot path.
#[cfg(euk_k3)]
#[allow(dead_code)]
mod k3;
// K-SERVICE process lifecycle and capability adapters are opt-in and compile-only.
#[cfg(euk_k_service)]
#[allow(dead_code)]
mod k_service;

#[macro_export]
macro_rules! k3_handle_user_fault {
    ($frame:expr) => {
        #[cfg(euk_k3_runtime)]
        {
            let __euk_cr2 = if $frame.vector == 14 {
                unsafe { $crate::traps::read_cr2() }
            } else {
                0
            };
            if $crate::k3::runtime::handle_user_fault($frame, __euk_cr2) {
                return;
            }
        }
    };
}
