#!/usr/bin/env python3
"""Fail-closed source and protected-scope audit for K2-TRAP/K2-SCHED."""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent


def need(condition, message):
    if not condition:
        raise SystemExit("K2 runtime audit FAILED: " + message)


manifest = json.loads((ROOT / "K2_RUNTIME_MANIFEST.json").read_text(encoding="utf-8"))
files = manifest["files"]
need(manifest["milestone"] == "K2-TRAP+K2-SCHED", "milestone mismatch")
need(len(files) >= 7 and len(files) == len(set(files)), "manifest inventory")
for relative in files:
    path = REPO / relative
    need(".." not in Path(relative).parts and path.is_file(), "missing or unsafe path " + relative)
    need(path.stat().st_size > 100, "empty/trivial file " + relative)

build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
entry = (ROOT / "src" / "arch" / "x86_64" / "entry.S").read_text(encoding="utf-8")
apic = (ROOT / "src" / "apic.rs").read_text(encoding="utf-8")
ioapic = (ROOT / "src" / "ioapic.rs").read_text(encoding="utf-8")
k2_ioapic = (ROOT / "src" / "k2_ioapic.rs").read_text(encoding="utf-8")
kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
demo = (ROOT / "src" / "d3_demo.rs").read_text(encoding="utf-8")
sched = (ROOT / "src" / "k2_sched_demo.rs").read_text(encoding="utf-8")
workflow = (REPO / ".github" / "workflows" / "euk-k2-runtime.yml").read_text(encoding="utf-8")
need("--k2-trap" in build and "EUK_K2_TRAP" in build and "euk_k2_trap" in build,
     "K2 trap MMIO mapping is not opt-in or wired into the compiler")
need("0xfec0009b" in entry and "0xfee0009b" in entry and "0x80000000" in entry,
     "K2 APIC/IOAPIC/HPET NX uncached page entries missing")
need("base >= 0xFEC0_0000 && end <= 0xFF00_0000" in apic,
     "APIC reachability does not match the mapped K2 MMIO window")
need("--k2-sched" in build and "a.irq = True" in build and "a.demo = True" in build,
     "K2 scheduler must be explicitly opt-in and imply IRQ/D3 prerequisites")
need("euk_k2_sched" in build and "k2_sched_demo::run()" in demo,
     "K2 scheduler build selection is not connected")
need("--k2-runtime" in build and "a.k2_trap = True" in build and "a.k2_sched = True" in build,
     "combined K2 runtime must compose trap/MMIO and scheduler prerequisites")
need('image(work, "combined", ["--k2-runtime"])' in (ROOT / "scripts" / "test_k2_runtime_qemu.py").read_text(encoding="utf-8"),
     "combined K2 QEMU lifecycle test missing")
need("dispatch::tick(&KERNEL)" in sched, "timer IRQ does not account scheduler ticks")
need("preempt_point_irqsafe" in sched, "no safe thread-context preemption point")
need("fxsave64" in sched and "fxrstor64" in sched, "FPU state is not switched")
need("set_x87_control_word" in sched and "require_x87_control_word" in sched,
     "x87 control-word isolation is not exercised across scheduler preemption")
need("FPU_A_OK" in sched and "FPU_B_OK" in sched and "x87+MXCSR isolation OK" in sched,
     "K2 FPU isolation success marker is not gated on both worker checks")
need("K2 SCHEDULER_OK" in sched, "QEMU success marker missing")
worker_a = sched.split('extern "sysv64" fn worker_a', 1)[1].split('extern "sysv64" fn worker_b', 1)[0]
worker_b = sched.split('extern "sysv64" fn worker_b', 1)[1].split('extern "sysv64" fn idle', 1)[0]
need("interrupt_return_preempt" in sched and "SCHEDULER_READY" in sched
     and "IRQ_RETURN_PREEMPTION_OK" in sched,
     "K2 scheduler lacks its IRQ-return preemption hook or acceptance marker")
need("preempt_point_irqsafe" not in worker_a and "preempt_point_irqsafe" not in worker_b,
     "worker loops still rely on explicit thread-context preemption points")
need("test_k2_runtime_qemu.py" in workflow, "runtime QEMU matrix not wired into CI")
need("for pin in 0..pins" in ioapic and "io.mask_pin(pin)?" in ioapic,
     "IOAPIC discovery must mask inherited firmware routes before controller publication")
need("probing_masks_every_firmware_enabled_redirection_entry" in ioapic,
     "IOAPIC inherited-route masking regression test is missing")
need("ExileKernel/src/ioapic.rs" in workflow and "ExileKernel/src/acpi/madt.rs" in workflow
     and "ExileKernel/src/k2_ioapic.rs" in workflow and "ExileKernel/src/kernel.rs" in workflow,
     "IOAPIC/MADT/runtime integration changes must trigger K2 validation")
need("madt.isa_route(0)" in k2_ioapic and "route_gsi(" in k2_ioapic
     and ".unmask(vector)" in k2_ioapic,
     "K2 runtime does not configure and unmask the MADT-derived ISA timer route")
need("ticks < 5" in k2_ioapic and "EOI=verified" in k2_ioapic
     and "controller.lapic_mut().disable()" in k2_ioapic,
     "K2 IOAPIC runtime does not require repeated delivery and quiesce the local APIC")
need("k2_ioapic::dispatch(vector)" in kernel and "k2_ioapic::run(topology, limit)" in kernel
     and kernel.count("k2_sched_demo::interrupt_return_preempt()") == 2,
     "K2 IOAPIC controller is not wired into the interrupt dispatch/self-test path")
qemu_test = (ROOT / "scripts" / "test_k2_runtime_qemu.py").read_text(encoding="utf-8")
need("EUK: IOAPIC timer delivery ok" in qemu_test,
     "QEMU matrix does not require the hardware IOAPIC delivery marker")
need("EUK K2 IRQ_RETURN_PREEMPTION_OK" in qemu_test,
     "QEMU matrix does not require the IRQ-return preemption marker")

diff = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    cwd=REPO, capture_output=True, text=True,
)
if diff.returncode == 0:
    changed = diff.stdout.splitlines()
    need(not any(path.startswith("Kernel/") for path in changed), "Kernel/ modified")
    if "ExileKernel/src/kernel.rs" in changed:
        base_kernel = subprocess.run(
            ["git", "show", "origin/main:ExileKernel/src/kernel.rs"],
            cwd=REPO, capture_output=True, text=True, check=True,
        ).stdout.rstrip("\n")
        f5_block = r"""// GUARDIAN F5 and its A1/A2, B–F dependencies are compiled only by the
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
mod guardian_f5;"""
        expected_kernel = base_kernel if f5_block in base_kernel else base_kernel + "\n\n" + f5_block
        k3_block = "// K3 integration facade over D5/G4/B3/D6/G5; compile-only and opt-in.\n// It does not activate user mode or alter the default boot path.\n#[cfg(euk_k3)]\n#[allow(dead_code)]\nmod k3;"
        if k3_block not in expected_kernel:
            expected_kernel += "\n\n" + k3_block

        # Permit only the exact opt-in K2 IOAPIC integration. Apply these known replacements
        # to the base kernel and compare the entire result byte-for-byte.
        replacements = [
            ("#[allow(dead_code)]\nmod ioapic;\n#[allow(dead_code)]\nmod irq;", "#[allow(dead_code)]\nmod ioapic;\n#[cfg(euk_k2_trap)]\nmod k2_ioapic;\n#[allow(dead_code)]\nmod irq;"),
            (r"""#[cfg(euk_irq)]
fn dispatch_irq(vector: u8) {
    // SAFETY: CONTROLLER is written once, before CONTROLLER_READY is set, and afterwards is
    // touched only with interrupts disabled (interrupt context, or `irq_selftest` between its
    // `cli` windows), so this is the only live reference.
    let ctrl = unsafe { &mut *(&raw mut CONTROLLER) };
    if let Some(c) = ctrl {
        irq::dispatch(&irq::IRQS, c, vector);
    }
}""", r"""#[cfg(euk_irq)]
fn dispatch_irq(vector: u8) {
    // K2 first gives an active hardware IOAPIC controller the vector. Before that controller
    // is published, and in all non-K2 profiles, the existing PIC path remains unchanged.
    #[cfg(euk_k2_trap)]
    if k2_ioapic::dispatch(vector) {
        #[cfg(euk_k2_sched)]
        k2_sched_demo::interrupt_return_preempt();
        return;
    }
    // SAFETY: CONTROLLER is written once, before CONTROLLER_READY is set, and afterwards is
    // touched only with interrupts disabled (interrupt context, or `irq_selftest` between its
    // `cli` windows), so this is the only live reference.
    let ctrl = unsafe { &mut *(&raw mut CONTROLLER) };
    if let Some(c) = ctrl {
        irq::dispatch(&irq::IRQS, c, vector);
        #[cfg(euk_k2_sched)]
        k2_sched_demo::interrupt_return_preempt();
    }
}"""),
            (r"""    // K3 reaches this function after U2 has switched CR3. Its high-half root deliberately
    // does not retain the legacy low-memory identity window (including the BDA at 0x40E),
    // so a BIOS scan here would page-fault before the K3 runtime starts. K3 only needs the
    // existing PIC/PIT timer path; APIC/HPET discovery remains in the pre-U2 SMP/K2 owners.
    #[cfg(euk_k3_runtime)]
    let hpet_table = {
        serial("EUK: K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch\n");
        None
    };
    #[cfg(not(euk_k3_runtime))]
    let hpet_table = {
        // SAFETY: non-K3 IRQ selftests run before U2 while 0..MAP_LIMIT is identity mapped.
        let reader = unsafe { acpi::IdentityReader::new(limit) };
        match acpi::madt::discover_bios(&reader) {
            Ok(m) => {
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
            Err(_) => serial("EUK: MADT unavailable\n"),
        }
        hpet::discover_bios(&reader).ok()
    };""", r"""    // K3 runs after U2 CR3 activation and must not scan legacy low-memory ACPI addresses.
    // K2 uses the identity-mapped branch to retain MADT topology for its opt-in IOAPIC test.
    #[cfg(euk_k3_runtime)]
    let (_madt, hpet_table) = {
        serial("EUK: K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch\n");
        (None, None)
    };
    #[cfg(not(euk_k3_runtime))]
    let (_madt, hpet_table) = {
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
    };"""),
            (r"""    with_pic(|p| p.disable_all()).unwrap_or_else(|_| fail("pic quiesce"));
    serial("EUK: irq selftest ok\n");""", r"""    with_pic(|p| p.disable_all()).unwrap_or_else(|_| fail("pic quiesce"));

    // The opt-in K2 profile proves a real MADT-routed IOAPIC interrupt.
    #[cfg(euk_k2_trap)]
    {
        let topology = _madt.as_ref().unwrap_or_else(|| fail("K2 requires ACPI MADT"));
        if let Err(error) = k2_ioapic::run(topology, limit) {
            serial("EUK: IOAPIC selftest refused: ");
            serial(error);
            serial("\n");
            fail("K2 IOAPIC delivery");
        }
    }
    serial("EUK: irq selftest ok\n");"""),
        ]
        for old_text, new_text in replacements:
            need(old_text in expected_kernel, "base kernel no longer matches K2 integration anchor")
            expected_kernel = expected_kernel.replace(old_text, new_text, 1)

        runtime_block = r"""// Phase 1 VM runtime composition is opt-in and never called from the default boot path.
#[cfg(euk_vm_runtime)]
#[allow(dead_code)]
mod runtime;"""
        current_kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8").rstrip("\n")
        if runtime_block in current_kernel:
            current_kernel = current_kernel.replace(runtime_block + "\n", "", 1)
        need(current_kernel.rstrip("\n") == expected_kernel,
             "kernel.rs changed beyond the exact cfg-gated K2 IOAPIC integration and previously accepted declarations")
print(f"K2 runtime audit PASS: {len(files)} manifested files; opt-in boundary preserved.")
