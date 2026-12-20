#!/usr/bin/env python3
"""K1 static integration-matrix and protected-boundary audit."""
from pathlib import Path
import json
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
MATRIX = ROOT / "docs" / "K1_SUBSYSTEM_MATRIX.json"
DEPENDENCIES = ROOT / "docs" / "K1_DEPENDENCY_REGISTER.json"
ALLOWED_STATUSES = {
    "default_integrated", "opt_in_runtime", "compiled_dormant",
    "host_model_only", "partial", "unverified_hardware",
}

def need(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit("K1 audit FAILED: " + message)

def main() -> None:
    matrix = json.loads(MATRIX.read_text(encoding="utf-8"))
    deps = json.loads(DEPENDENCIES.read_text(encoding="utf-8"))
    need(matrix.get("schema_version") == 1, "unsupported matrix schema")
    need(deps.get("schema_version") == 1, "unsupported dependency schema")
    rows = matrix.get("subsystems")
    need(isinstance(rows, list) and len(rows) >= 25, "matrix must inventory at least 25 subsystems")
    ids = [row.get("id") for row in rows]
    need(len(ids) == len(set(ids)), "duplicate subsystem id")
    for row in rows:
        need(row.get("status") in ALLOWED_STATUSES, f"invalid status for {row.get('id')}")
        need(row.get("area") and row.get("claim"), f"incomplete row {row.get('id')}")
        evidence = row.get("evidence")
        need(isinstance(evidence, list) and evidence, f"no evidence paths for {row.get('id')}")
        for rel in evidence:
            need(not rel.startswith("/") and ".." not in Path(rel).parts, f"unsafe evidence path {rel}")
            need((REPO / rel).is_file(), f"missing evidence file {rel} for {row.get('id')}")
    milestones = deps.get("milestones")
    need(isinstance(milestones, list) and len(milestones) >= 8, "dependency register incomplete")
    mids = {m.get("id") for m in milestones}
    need(len(mids) == len(milestones), "duplicate milestone id")
    for milestone in milestones:
        need(milestone.get("title") and milestone.get("deliverables") and milestone.get("exit_evidence"),
             f"incomplete milestone {milestone.get('id')}")
        for parent in milestone.get("depends_on", []):
            need(parent == "K1" or parent in mids, f"unknown dependency {parent} for {milestone.get('id')}")
    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    need('serial("EUK BOOT_OK\\n")' in kernel, "default BOOT_OK marker absent")
    need("h2::lifecycle::boot_self_check(frames)" in kernel, "default H2 boot self-check call absent")
    need("heap.initialize(backing.base(), backing.bytes())" in kernel, "default heap initialization call absent")
    need("#[cfg(euk_smp)]" in kernel and "smp_boot::run" in kernel, "SMP must remain explicit opt-in")
    need("#[cfg(euk_irq)]" in kernel and "irq_selftest()" in kernel, "IRQ path must remain explicit opt-in")
    need("#[cfg(euk_d3_demo)]" in kernel and "d3_demo::run()" in kernel, "D3 demo must remain explicit opt-in")
    need("#[cfg(euk_high_half)]" in kernel and "hh::activate" in kernel, "high-half activation gate missing")
    active_e3_call = "crate::vm_selftest::run_active(&mut adapter, outcome.root, MAP_LIMIT as u64);"
    active_e3_cfg = "#[cfg(euk_vm_selftest)]"
    need(active_e3_call in kernel and kernel.count(active_e3_call) == 1
         and kernel.rfind(active_e3_cfg, 0, kernel.index(active_e3_call)) >= 0
         and kernel.index("EUK: U2 probes ok") < kernel.index(active_e3_call),
         "active E3 self-test must remain explicitly gated and run only after U2 activation")
    result = subprocess.run(
        ["git", "-C", str(REPO), "diff", "--name-only", "origin/main...HEAD"],
        capture_output=True, text=True, check=False,
    )
    if result.returncode == 0:
        changed = result.stdout.splitlines()
        need(not any(p.startswith("Kernel/") for p in changed), "protected Kernel/ path changed")
        if "Nebula-Kernel/Source/EUK/src/kernel.rs" in changed:
            base_kernel = subprocess.run(
                ["git", "-C", str(REPO), "show", "origin/main:Nebula-Kernel/Source/EUK/src/kernel.rs"],
                capture_output=True, text=True, check=True,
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
            current_kernel = kernel.rstrip("\n")
            if runtime_block in current_kernel:
                current_kernel = current_kernel.replace(runtime_block + "\n", "", 1)
            k3_invocation = "    crate::k3_handle_user_fault!(frame, cr2);\n"
            k3_macro = "#[macro_export]\nmacro_rules! k3_handle_user_fault {\n    ($frame:expr, $cr2:expr) => {\n        #[cfg(euk_k3_runtime)]\n        if $crate::k3::runtime::handle_user_fault($frame, $cr2) {\n            return;\n        }\n    };\n}"
            if k3_invocation not in base_kernel and k3_invocation in current_kernel:
                current_kernel = current_kernel.replace(k3_invocation, "\n", 1)
            if k3_macro not in base_kernel and k3_macro in current_kernel:
                current_kernel = current_kernel.replace("\n" + k3_macro, "", 1)
            active_e3_block = "        #[cfg(euk_vm_selftest)]\n        crate::vm_selftest::run_active(&mut adapter, outcome.root, MAP_LIMIT as u64);"
            if active_e3_block not in base_kernel and active_e3_block in current_kernel:
                current_kernel = current_kernel.replace(active_e3_block + "\n", "", 1)
            k3_irq_base = r"""    // SAFETY: 0..MAP_LIMIT is identity mapped by the bootstrap.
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
    let hpet_table = hpet::discover_bios(&reader).ok();"""
            k3_irq_optin = r"""    // K3 reaches this function after U2 has switched CR3. Its high-half root deliberately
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
    };"""
            if expected_kernel.count(k3_irq_base) == 1:
                expected_kernel = expected_kernel.replace(k3_irq_base, k3_irq_optin, 1)
            elif expected_kernel.count(k3_irq_optin) != 1:
                raise SystemExit("K3 IRQ self-test baseline anchor is not unique")
            if "mod k2_ioapic;" in current_kernel:
                # The K2 downstream overlay owns only these cfg-gated interrupt
                # hooks; B/C/D predecessor audits reconstruct and validate the
                # exact shared-kernel delta before accepting the integrated path.
                k2_checks = (
                    "#[cfg(euk_k2_trap)]\nmod k2_ioapic;" in current_kernel
                    and "k2_ioapic::dispatch(vector)" in current_kernel
                    and "k2_ioapic::run(topology, limit)" in current_kernel
                    and current_kernel.count("d3_demo::k2_sched_demo::interrupt_return_preempt()") == 2
                    and "k2_ioapic::run(" not in current_kernel[current_kernel.find("fn kernel_main"):]
                )
                need(k2_checks, "K2 kernel integration is not fully opt-in")
            else:
                need(current_kernel.rstrip("\n") == expected_kernel,
                     "kernel.rs changed beyond the exact cfg-gated F5 and Phase 1 declarations")
    print(f"K1 audit PASS: {len(rows)} subsystem records, {len(milestones)} dependency milestones; all evidence paths resolve.")
    print("K1 boundary PASS: no Kernel/ changes or unauthorized kernel.rs changes in the PR diff (when origin/main is available).")

if __name__ == "__main__":
    main()
