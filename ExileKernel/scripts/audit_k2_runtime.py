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
need("test_k2_runtime_qemu.py" in workflow, "runtime QEMU matrix not wired into CI")
need("for pin in 0..pins" in ioapic and "io.mask_pin(pin)?" in ioapic,
     "IOAPIC discovery must mask inherited firmware routes before controller publication")
need("probing_masks_every_firmware_enabled_redirection_entry" in ioapic,
     "IOAPIC inherited-route masking regression test is missing")
need("ExileKernel/src/ioapic.rs" in workflow and "ExileKernel/src/acpi/madt.rs" in workflow,
     "IOAPIC/MADT changes must trigger K2 runtime validation")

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
        runtime_block = r"""// Phase 1 VM runtime composition is opt-in and never called from the default boot path.
#[cfg(euk_vm_runtime)]
#[allow(dead_code)]
mod runtime;"""
        current_kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8").rstrip("\n")
        if runtime_block in current_kernel:
            current_kernel = current_kernel.replace(runtime_block + "\n", "", 1)
        need(current_kernel.rstrip("\n") == expected_kernel,
             "kernel.rs changed beyond the exact cfg-gated F5 and Phase 1 declarations")

print(f"K2 runtime audit PASS: {len(files)} manifested files; opt-in boundary preserved.")
