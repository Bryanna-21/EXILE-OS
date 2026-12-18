//! Opt-in K2 hardware IOAPIC delivery self-test.
//!
//! This path is enabled only by --k2-trap/--k2-runtime. It reuses the C3 MADT parser,
//! IRQ table, timer handler and APIC/IOAPIC drivers. It does not change the default boot path.
use core::sync::atomic::{AtomicBool, Ordering};

use crate::acpi::madt::Madt;
use crate::apic::{
    self, ApicRegs, LocalApic, Msr, REG_LINT0, REG_LINT1, REG_LVT_CMCI, REG_LVT_ERROR,
    REG_LVT_PERF, REG_LVT_THERMAL, REG_LVT_TIMER, REG_SVR, REG_TPR, VolatileMmio, XApicRegs,
};
use crate::cpu::{CpuInfo, Feature};
use crate::ioapic::ApicController;
use crate::irq::{self, InterruptController, LEGACY_BASE, SPURIOUS_VECTOR};
use crate::pic;
use crate::pit::Pit;
use crate::timer::{self, TimerSource};

type HardwareController = ApicController<XApicRegs<VolatileMmio>, VolatileMmio>;

static READY: AtomicBool = AtomicBool::new(false);
static mut CONTROLLER: Option<HardwareController> = None;

#[derive(Clone, Copy)]
struct SavedLocalApic {
    svr: u32,
    tpr: u32,
    max_lvt: u8,
    lvts: [u32; 7],
}

const LVT_REGS: [(u32, u8); 7] = [
    (REG_LVT_TIMER, 0),
    (REG_LINT0, 3),
    (REG_LINT1, 3),
    (REG_LVT_ERROR, 3),
    (REG_LVT_PERF, 4),
    (REG_LVT_THERMAL, 5),
    (REG_LVT_CMCI, 6),
];

fn save_local_apic<R: ApicRegs>(lapic: &mut LocalApic<R>, max_lvt: u8) -> SavedLocalApic {
    let regs = lapic.regs_mut();
    let mut lvts = [0; 7];
    for (index, (register, minimum)) in LVT_REGS.iter().copied().enumerate() {
        if max_lvt >= minimum {
            lvts[index] = regs.read(register);
        }
    }
    SavedLocalApic {
        svr: regs.read(REG_SVR),
        tpr: regs.read(REG_TPR),
        max_lvt,
        lvts,
    }
}

/// Restore every local-APIC register changed by LocalApic::init. In particular, LINT0's
/// firmware virtual-wire ExtINT route must not remain masked or later legacy PIC IRQs stall.
fn restore_local_apic<R: ApicRegs>(lapic: &mut LocalApic<R>, saved: SavedLocalApic) {
    lapic.disable();
    let regs = lapic.regs_mut();
    for (index, (register, minimum)) in LVT_REGS.iter().copied().enumerate() {
        if saved.max_lvt >= minimum {
            regs.write(register, saved.lvts[index]);
        }
    }
    regs.write(REG_TPR, saved.tpr);
    regs.write(REG_SVR, saved.svr);
}

/// Called by the common interrupt entry before the legacy PIC dispatcher.
/// Returns true only after the APIC controller has been fully published.
pub(super) fn dispatch(vector: u8) -> bool {
    if !READY.load(Ordering::Acquire) {
        return false;
    }
    // SAFETY: CONTROLLER is published once before READY and is only accessed with IF=0,
    // either from interrupt context or from the bounded self-test after CLI.
    let controller = unsafe { &mut *(&raw mut CONTROLLER) };
    if let Some(controller) = controller {
        irq::dispatch(&irq::IRQS, controller, vector);
        true
    } else {
        false
    }
}

/// Exercises a real PIT -> MADT ISA override -> IOAPIC -> local APIC -> IRQ dispatcher path.
/// A successful run requires repeated timer interrupts; the IRQ dispatcher EOIs the LAPIC
/// after every delivered vector. The line remains masked on every exit path.
pub(super) fn run(madt: &Madt, map_limit: u64) -> Result<u64, &'static str> {
    if madt.ioapics().is_empty() {
        return Err("MADT has no IOAPIC");
    }
    if !apic::mmio_reachable(madt.lapic_address, 0x400, map_limit) {
        return Err("local APIC MMIO is not mapped");
    }
    if madt.ioapics().iter().any(|entry| {
        !apic::mmio_reachable(
            entry.address as u64,
            crate::ioapic::IOAPIC_WINDOW_LEN as u64,
            map_limit,
        )
    }) {
        return Err("IOAPIC MMIO is not mapped");
    }

    // SAFETY: CPUID is available (the bootstrap already verified x86-64 CPU support).
    let cpu = unsafe { CpuInfo::detect() }.ok_or("CPUID unavailable")?;
    if !cpu.features.has(Feature::Apic) {
        return Err("local APIC feature unavailable");
    }

    // SAFETY: ring 0; CPUID confirmed APIC support and configure_msr validates the MADT base.
    let mut msr = unsafe { apic::HwMsr::new() };
    let original_apic_base = msr.rdmsr(apic::IA32_APIC_BASE);
    if apic::configure_msr(&mut msr, apic::Mode::XApic, Some(madt.lapic_address)).is_err() {
        msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
        return Err("local APIC MSR configuration failed");
    }

    // SAFETY: the bootstrap maps the validated LAPIC and IOAPIC windows as uncached device
    // memory in the opt-in K2 image. This is a single-BSP test with interrupts disabled.
    let lapic_mmio = unsafe { VolatileMmio::new(madt.lapic_address as usize, 0x400) };
    let mut lapic = LocalApic::new(XApicRegs(lapic_mmio));
    let (_, max_lvt) = match lapic.version() {
        Ok(version) => version,
        Err(_) => {
            msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
            return Err("local APIC version unavailable");
        }
    };
    let saved_lapic = save_local_apic(&mut lapic, max_lvt);
    if lapic.init(SPURIOUS_VECTOR).is_err() {
        restore_local_apic(&mut lapic, saved_lapic);
        msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
        return Err("local APIC initialization failed");
    }
    let destination = lapic.id();
    let destination = match u8::try_from(destination) {
        Ok(id) => id,
        Err(_) => {
            restore_local_apic(&mut lapic, saved_lapic);
            msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
            return Err("xAPIC destination ID exceeds 8 bits");
        }
    };

    let mut controller = ApicController::new(lapic);
    if controller
        .add_from_madt(madt, |entry| {
            // SAFETY: each address was checked against the opt-in uncached K2 MMIO window above.
            Some(unsafe {
                VolatileMmio::new(entry.address as usize, crate::ioapic::IOAPIC_WINDOW_LEN)
            })
        })
        .is_err()
    {
        restore_local_apic(controller.lapic_mut(), saved_lapic);
        msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
        return Err("IOAPIC discovery or initialization failed");
    }

    // Quiesce firmware-inherited redirection entries before publishing the K2 controller.
    let mut mask_failed = false;
    for index in 0..controller.ioapic_count() {
        let Some(io) = controller.ioapic(index) else {
            mask_failed = true;
            break;
        };
        for pin in 0..io.pins() {
            if io.mask_pin(pin).is_err() {
                mask_failed = true;
                break;
            }
        }
        if mask_failed {
            break;
        }
    }
    if mask_failed {
        restore_local_apic(controller.lapic_mut(), saved_lapic);
        msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
        return Err("firmware IOAPIC redirection masking failed");
    }

    // IRQ0 is routed through the MADT's ISA override (normally GSI 2 on PC-compatible systems).
    let route = madt.isa_route(0);
    let vector = LEGACY_BASE;
    if timer::install(&irq::IRQS, vector).is_err() {
        restore_local_apic(controller.lapic_mut(), saved_lapic);
        msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
        return Err("timer IRQ registration failed");
    }
    if controller
        .route_gsi(
            route.gsi,
            vector,
            destination,
            route.polarity,
            route.trigger,
        )
        .is_err()
    {
        restore_local_apic(controller.lapic_mut(), saved_lapic);
        msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
        let _ = timer::uninstall(&irq::IRQS, vector);
        return Err("IOAPIC timer route programming failed");
    }

    // Publish the complete controller only after the handler and masked route both exist.
    // SAFETY: one writer, IF=0, and no other APIC controller is active in this BSP self-test.
    unsafe { *(&raw mut CONTROLLER) = Some(controller) };
    READY.store(true, Ordering::Release);

    let mut pit = Pit::new(unsafe { pic::HwPorts::new() });
    let rate = match pit.start_periodic(100) {
        Ok(rate) => rate,
        Err(_) => {
            cleanup(
                vector,
                route.gsi,
                &mut pit,
                saved_lapic,
                &mut msr,
                original_apic_base,
            );
            return Err("PIT failed to start for IOAPIC delivery");
        }
    };
    if timer::CLOCK.configure(rate).is_err() {
        cleanup(
            vector,
            route.gsi,
            &mut pit,
            saved_lapic,
            &mut msr,
            original_apic_base,
        );
        return Err("timer clock rejected PIT rate");
    }
    timer::CLOCK.reset();

    // The route is still masked until the timer source and handler are ready.
    let unmask = {
        // SAFETY: IF=0; controller was published above.
        let controller = unsafe { &mut *(&raw mut CONTROLLER) };
        controller
            .as_mut()
            .map(|controller| controller.unmask(vector))
    };
    if !matches!(unmask, Some(Ok(()))) {
        cleanup(
            vector,
            route.gsi,
            &mut pit,
            saved_lapic,
            &mut msr,
            original_apic_base,
        );
        return Err("IOAPIC timer route could not be unmasked");
    }

    // SAFETY: IDT is loaded, the IOAPIC handler is registered, the PIC is masked, and the
    // controller is published. Every interrupt is dispatched through the APIC controller.
    unsafe { irq::enable_interrupts() };
    let mut reached = false;
    for _ in 0..400_000_000u32 {
        if timer::CLOCK.ticks() >= 5 {
            reached = true;
            break;
        }
        core::hint::spin_loop();
    }
    // SAFETY: ring 0; stop observing before masking and releasing the route.
    unsafe { irq::disable_interrupts() };
    let ticks = timer::CLOCK.ticks();

    cleanup(
        vector,
        route.gsi,
        &mut pit,
        saved_lapic,
        &mut msr,
        original_apic_base,
    );
    if !reached || ticks < 5 {
        return Err("no repeated hardware IOAPIC timer delivery (EOI/preemption path failed)");
    }

    super::serial("EUK: IOAPIC timer delivery ok ticks=");
    super::serial_dec(ticks);
    super::serial(" EOI=verified\n");
    Ok(ticks)
}

fn cleanup(
    vector: u8,
    gsi: u32,
    pit: &mut Pit<pic::HwPorts>,
    saved_lapic: SavedLocalApic,
    msr: &mut apic::HwMsr,
    original_apic_base: u64,
) {
    // SAFETY: called with IF=0; dispatch is quiescent before the controller is unpublished.
    if let Some(controller) = unsafe { &mut *(&raw mut CONTROLLER) }.as_mut() {
        let _ = controller.mask(vector);
        let _ = controller.unroute_gsi(gsi);
        restore_local_apic(controller.lapic_mut(), saved_lapic);
    }
    READY.store(false, Ordering::Release);
    pit.stop();
    let _ = timer::uninstall(&irq::IRQS, vector);
    // SAFETY: IF=0, route masked, source stopped and no handler can be in flight.
    unsafe { *(&raw mut CONTROLLER) = None };
    msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base);
}
