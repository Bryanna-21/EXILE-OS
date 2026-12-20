#!/usr/bin/env python3
"""Fail-closed source and protected-scope audit for K2-TRAP/K2-SCHED."""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]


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
need('#[cfg(euk_k2_sched)]\n#[path = "k2_sched_demo.rs"]\npub(super) mod k2_sched_demo;' in demo,
     "D3-owned K2 scheduler module is not visible to the crate interrupt dispatcher")
need("pub(crate) fn interrupt_return_preempt()" in sched,
     "K2 IRQ-return hook is not visible to the kernel dispatcher")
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
need("for index in 0..controller.ioapic_count()" in k2_ioapic
     and "io.mask_pin(pin)" in k2_ioapic
     and "firmware IOAPIC redirection masking failed" in k2_ioapic,
     "K2 runtime must quiesce firmware-inherited IOAPIC routes before publication")
need("pub fn mask_pin" in ioapic,
     "IOAPIC driver does not expose the pin-masking API required by K2")
need("Nebula-Kernel/Source/EUK/src/ioapic.rs" in workflow and "Nebula-Kernel/Source/EUK/src/acpi/madt.rs" in workflow
     and "Nebula-Kernel/Source/EUK/src/k2_ioapic.rs" in workflow and "Nebula-Kernel/Source/EUK/src/kernel.rs" in workflow,
     "IOAPIC/MADT/runtime integration changes must trigger K2 validation")
need("madt.isa_route(0)" in k2_ioapic and "route_gsi(" in k2_ioapic
     and ".unmask(vector)" in k2_ioapic,
     "K2 runtime does not configure and unmask the MADT-derived ISA timer route")
need("ticks < 5" in k2_ioapic and "EOI=verified" in k2_ioapic
     and "restore_local_apic(controller.lapic_mut(), saved_lapic)" in k2_ioapic
     and "lapic.disable();" in k2_ioapic and "REG_LINT0" in k2_ioapic
     and "REG_SVR" in k2_ioapic
     and "msr.wrmsr(apic::IA32_APIC_BASE, original_apic_base)" in k2_ioapic,
     "K2 IOAPIC runtime must require repeated delivery and restore pre-test local-APIC state")
need("k2_ioapic::dispatch(vector)" in kernel and "k2_ioapic::run(topology, limit)" in kernel
     and kernel.count("d3_demo::k2_sched_demo::interrupt_return_preempt()") == 2,
     "K2 IOAPIC controller is not wired into the interrupt dispatch/self-test path")
qemu_test = (ROOT / "scripts" / "test_k2_runtime_qemu.py").read_text(encoding="utf-8")
need("EUK: IOAPIC timer delivery ok" in qemu_test,
     "QEMU matrix does not require the hardware IOAPIC delivery marker")
need("EUK K2 IRQ_RETURN_PREEMPTION_OK" in qemu_test,
     "QEMU matrix does not require the IRQ-return preemption marker")

# Validate the K2-owned kernel integration structurally rather than comparing the
# entire file against a historical snapshot. kernel.rs is a shared integration point:
# main may legitimately advance K3/U4/other opt-in declarations independently.
diff = subprocess.run(
    ["git", "diff", "--diff-filter=ACMRTUXB", "--name-only", "origin/main...HEAD"],
    cwd=REPO, capture_output=True, text=True,
)
need(diff.returncode == 0, "unable to inspect the protected-path diff against origin/main")
changed = diff.stdout.splitlines()
need(not any(path.startswith("Kernel/") for path in changed), "Kernel/ modified")

need("#[cfg(euk_k2_trap)]\nmod k2_ioapic;" in kernel,
     "K2 IOAPIC module is not isolated behind euk_k2_trap")
need("k2_ioapic::dispatch(vector)" in kernel
     and "k2_ioapic::run(topology, limit)" in kernel,
     "K2 IOAPIC dispatch/self-test integration is missing")
need(kernel.count("d3_demo::k2_sched_demo::interrupt_return_preempt()") == 2,
     "K2 IRQ-return scheduling hook must cover IOAPIC and PIC dispatch")
print(f"K2 runtime audit PASS: {len(files)} manifested files; opt-in boundary preserved.")
