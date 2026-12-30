#!/usr/bin/env python3
"""Scope and security-boundary audit for GUARDIAN F6 validation."""
from __future__ import annotations

import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src"

F5_PATHS = {
    ".github/workflows/guardian-a2.yml",
    ".github/workflows/euk-k1-audit.yml",
    ".github/workflows/euk-k2-runtime.yml",
    "Nebula-Kernel/Source/EUK/scripts/audit_k1.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_k2_runtime.py",
    ".github/workflows/guardian-f5.yml",
    "Nebula-Kernel/Source/EUK/GUARDIAN_A2_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_F5_ARCHITECTURE.md",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_F5_RELEASE_NOTES.md",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_F5_VERIFICATION.md",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f5.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_f5.py",
    "Nebula-Kernel/Source/EUK/src/guardian_f/event.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_f/integration.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_f5/error.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_f5/gate.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_f5/mod.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_f5/tests.rs",
    "Nebula-Kernel/Source/EUK/src/kernel.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_a3/mod.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_a3/authorization.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_a3/tests.rs",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a3.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a3.py",
    ".github/workflows/guardian-a3.yml",
    "Nebula-Kernel/Source/EUK/src/guardian_a4/mod.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_a4/tests.rs",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A4_EARLY_BOOT_INITIALIZATION.md",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a4.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a4.py",
    ".github/workflows/guardian-a4.yml",
    "Nebula-Kernel/Source/EUK/src/guardian_a5/mod.rs",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py",
    ".github/workflows/guardian-a5.yml",
}
F6_PATHS = {
    ".github/workflows/guardian-f6.yml",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_F6_ARCHITECTURE.md",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_F6_RELEASE_NOTES.md",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_F6_VERIFICATION.md",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_f6.py",
    ".github/workflows/nebula-consolidation.yml",
    "Nebula-Kernel/scripts/audit_legacy_retirement.py",
}

PHASE1_PATHS = {
    ".github/workflows/euk-u2.yml",
    ".github/workflows/euk-smp-stress.yml",
    "Nebula-Kernel/Source/EUK/scripts/audit_u3.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_vm_runtime.py",
    "Nebula-Kernel/Source/EUK/scripts/build.py",
    "Nebula-Kernel/Source/EUK/scripts/test_f4.py",
    "Nebula-Kernel/Source/EUK/scripts/test_f4_guards.py",
    "Nebula-Kernel/Source/EUK/src/runtime/address_space_activation.rs",
    "Nebula-Kernel/Source/EUK/src/runtime/frame_ownership.rs",
    "Nebula-Kernel/Source/EUK/src/runtime/mod.rs",
    "Nebula-Kernel/Source/EUK/src/runtime/vm_runtime.rs",
}
K3_PATHS = {
    "Nebula-Kernel/Source/EUK/J2_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/J3_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py","Nebula-Kernel/Source/EUK/src/dispatch.rs", "Nebula-Kernel/Source/EUK/src/stacks.rs", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py", "Nebula-Kernel/Source/EUK/scripts/audit_k1.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py", "Nebula-Kernel/Source/EUK/scripts/audit_j1.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/src/d5/usermode.rs", "Nebula-Kernel/Source/EUK/I1_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_i1.py", "Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f7.py", ".github/workflows/euk-k3-user-execution.yml", "Nebula-Kernel/Source/EUK/K3_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k3.py", "Nebula-Kernel/Source/EUK/scripts/test_k3.py", "Nebula-Kernel/Source/EUK/scripts/build.py", "Nebula-Kernel/Source/EUK/src/kernel.rs", "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py", "Nebula-Kernel/Source/EUK/scripts/test_k3_ipc_runtime.py", "Nebula-Kernel/Source/EUK/src/k3/fixtures/ring3_smoke.S", ".github/workflows/euk-j5.yml", "Nebula-Kernel/Source/EUK/J4_MANIFEST.json", "Nebula-Kernel/Source/EUK/J5_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py", "Nebula-Kernel/Source/EUK/scripts/test_j5_integration.py", "Nebula-Kernel/Source/EUK/scripts/test_j5_j4_bridge.py", "Nebula-Kernel/Source/EUK/src/j4/firmware_bridge.rs", "Nebula-Kernel/Source/EUK/src/j4/mod.rs"}
K3_PREFIXES = {"Nebula-Kernel/Source/EUK/src/k3/"}
K2_PREFIXES = {"Nebula-Kernel/Source/EUK/src/e3/vm/"}
K5_PATHS = {".github/workflows/euk-k5-release-readiness.yml", "Nebula-Kernel/Source/EUK/src/k5/recovery_runtime.rs", "Nebula-Kernel/Source/EUK/src/k5/boot_auth.rs", "Nebula-Kernel/Source/EUK/src/k5/update_transaction.rs", "Nebula-Kernel/Source/EUK/scripts/audit_j4.py", "Nebula-Kernel/Source/EUK/K5_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5_security_boundary.py"}
I1_PATHS = {".github/workflows/euk-i1.yml"}
K4_PATHS = {".github/workflows/euk-k4-integration.yml", "Nebula-Kernel/Source/EUK/K4_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k4.py", "Nebula-Kernel/Source/EUK/src/k4/device_admission.rs", "Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs", "Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs", "Nebula-Kernel/Source/EUK/scripts/test_k4.py", "Nebula-Kernel/Source/EUK/scripts/test_k4_device_boundaries.py", "Nebula-Kernel/Source/EUK/src/d5/process.rs", "Nebula-Kernel/Source/EUK/src/k4/cross_cpu_teardown.rs", "Nebula-Kernel/Source/EUK/src/k4/mmio_ownership.rs", "Nebula-Kernel/Source/EUK/src/smp/cpu_local.rs", "Nebula-Kernel/Source/EUK/src/smp/local_apic.rs", "Nebula-Kernel/Source/EUK/src/smp/startup.rs", "Nebula-Kernel/Source/EUK/src/smp/timer.rs", "Nebula-Kernel/Source/EUK/src/apic.rs", "Nebula-Kernel/Source/EUK/src/k4/per_cpu_scheduler.rs", "Nebula-Kernel/Source/EUK/scripts/boot_test.py", "Nebula-Kernel/Source/EUK/src/smp/ipi.rs", "Nebula-Kernel/Source/EUK/src/k4/mod.rs", "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs"}
K_SERVICE_PATHS = {".github/workflows/euk-k-service.yml", "Nebula-Kernel/Source/EUK/K_SERVICE_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k_service.py", "Nebula-Kernel/Source/EUK/scripts/test_k_service.py", "Nebula-Kernel/Source/EUK/src/k_service/capability.rs", "Nebula-Kernel/Source/EUK/src/k_service/mod.rs", "Nebula-Kernel/Source/EUK/src/k_service/spawn.rs"}
K2_PATHS = {".github/workflows/euk-k2-memory.yml", "Nebula-Kernel/Source/EUK/K2_MEMORY_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k2_memory.py", "Nebula-Kernel/Source/EUK/scripts/test_k2_memory_qemu.py", "Nebula-Kernel/Source/EUK/scripts/test_vm_runtime_backend.py", "Nebula-Kernel/Source/EUK/scripts/test_f3_config.py", "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S", "Nebula-Kernel/Source/EUK/K2_RUNTIME_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/test_k2_runtime_qemu.py", "Nebula-Kernel/Source/EUK/src/k2_sched_demo.rs", "Nebula-Kernel/Source/EUK/src/d3_demo.rs", "Nebula-Kernel/Source/EUK/src/ioapic.rs", "Nebula-Kernel/Source/EUK/src/k2_ioapic.rs", "Nebula-Kernel/Source/EUK/docs/K2_COMPLETION_STATUS.md", "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs", "Nebula-Kernel/Source/EUK/src/vm_selftest.rs", "Nebula-Kernel/Source/EUK/src/u2/kernel_template.rs", "Nebula-Kernel/Source/EUK/src/u2/mapping_apply.rs", "Nebula-Kernel/Source/EUK/src/u2/verification.rs"}
K2_PREFIXES = {"Nebula-Kernel/Source/EUK/src/e3/vm/", "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs", "Nebula-Kernel/Source/EUK/src/vm_selftest.rs"}
F7_PATHS = {
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f7.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_f7.py",
    ".github/workflows/guardian-f7.yml",
}

K6_PATHS = {"Nebula-Kernel/Source/EUK/K6_MANIFEST.json"}

K7_PATHS = {
    ".github/workflows/euk-k7-certification.yml",
    "Nebula-Kernel/Source/EUK/K7_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/docs/K7_CERTIFICATION.md",
    "Nebula-Kernel/Source/EUK/scripts/audit_k7.py",
    "Nebula-Kernel/Source/EUK/scripts/test_k7.py",
}

# Nebula scheduler staging is a separate, branch-scoped source overlay.
NEBULA_STAGING_PATHS = {
    ".github/workflows/nebula-consolidation.yml",
    "Nebula-Kernel/Core/Scheduler/Cargo.toml",
    "Nebula-Kernel/Core/Scheduler/src/lib.rs",
    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
    "Nebula-Kernel/Source/EUK/src/sched.rs",
    "Nebula-Kernel/Source/EUK/src/runqueue.rs",
}

# J5 current-main validation updates its own scope audit; allow that single
# downstream audit file without broadening the GUARDIAN F5/F6 path inventory.
J5_VALIDATION_PATHS = {"Nebula-Kernel/Source/EUK/scripts/audit_j5.py"}

# The native-build workflow change only installs the pinned Rust bare-metal
# target required by the independent OMNI build. It does not alter GUARDIAN
# F5/F6 execution, permissions, or validation behavior.
NATIVE_BUILD_TOOLCHAIN_PATHS = {
    ".github/workflows/exile-native-kernel-build.yml",
    "Meta/CMake/Superbuild/CMakeLists.txt",
    "CMakeLists.txt",
    ".github/workflows/exile-os-build.yml",
    ".github/workflows/exile-kernel-boot.yml",
    "Meta/Exile/validation/exile_validate.py",
    "Nebula-Kernel/Source/OMNI/scripts/acceptance.py",
}

# The Nebula scheduler conformance gate is an isolated host/no_std test runner.
# These exact paths do not alter GUARDIAN F5/F6 code, policy, boot wiring or audits.
NEBULA_CONFORMANCE_PATHS = {
    ".github/workflows/nebula-scheduler-conformance.yml",
    "Nebula-Kernel/Source/EUK/scripts/test_nebula_scheduler.py",
}

# Exact scheduler source overlay for the consolidation delivery branch.
NEBULA_CONSOLIDATION_PATHS = {
    "Nebula-Kernel/Source/EUK/src/dispatch.rs",
    "Nebula-Kernel/Source/EUK/src/sched.rs",
}


def main() -> None:
    if __import__("os").environ.get("GITHUB_ACTIONS") == "true":
        subprocess.run(["git", "fetch", "origin", "main"], cwd=REPO, check=True,
                       capture_output=True, text=True)
        main_ref = "FETCH_HEAD"
    else:
        main_ref = "origin/main"
    changed = subprocess.check_output(
        ["git", "diff", "--diff-filter=ACMRTUXB", "--name-only", f"{main_ref}...HEAD"],
        cwd=REPO, text=True,
    ).splitlines()
    nebula_paths = NEBULA_STAGING_PATHS if __import__("os").environ.get("GITHUB_HEAD_REF") == "nebula/phase-2-scheduler-core-rebased-2026-12-19" or __import__("os").environ.get("GITHUB_REF_NAME") == "nebula/phase-2-scheduler-core-rebased-2026-12-19" else set()
    head = __import__("os").environ.get("GITHUB_HEAD_REF") or __import__("os").environ.get("GITHUB_REF_NAME")
    inventory_paths = ({"Nebula-Kernel/CONSOLIDATION.json", "Meta/Exile/validation/tests/test_exile_validate.py"}
                       if head == "nebula/post-retirement-inventory-2026-12-21" else set())
    consolidation_paths = (NEBULA_CONSOLIDATION_PATHS
                           if head == "nebula/one-kernel-final-consolidation-2026-12-21" else set())
    boot_profile_paths = ({"Nebula-Kernel/Source/OMNI/build.sh"}
                          if head in {"nebula/default-canonical-runtime-2026-12-21",
                                      "nebula/memory-contract-abi-2026-12-21",
                                      "nebula/euk-h2-memory-adapter-2026-12-21",
                                      "nebula/omni-frame-provider-adapter-2026-12-21",
                                      "nebula/memory-physical-access-bridge-2026-12-21",
                                      "nebula/d5-address-space-contract-adapter-2026-12-21",
                                      "nebula/omni-address-space-contract-adapter-2026-12-21",
                                      "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"} else set())
    memory_contract_paths = ({"Nebula-Kernel/Core/Memory/Cargo.toml",
                              "Nebula-Kernel/Core/Memory/src/lib.rs",
                              "Nebula-Kernel/Core/Memory/src/contract.rs",
                              "Nebula-Kernel/Core/Memory/README.md",
                              ".github/workflows/nebula-consolidation.yml"}
                             if head in {"nebula/memory-contract-abi-2026-12-21",
                                         "nebula/euk-h2-memory-adapter-2026-12-21",
                                         "nebula/omni-frame-provider-adapter-2026-12-21",
                                         "nebula/memory-physical-access-bridge-2026-12-21",
                                         "nebula/d5-address-space-contract-adapter-2026-12-21",
                                         "nebula/omni-address-space-contract-adapter-2026-12-21",
                                      "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"} else set())
    memory_adapter_paths = ({"Nebula-Kernel/Source/EUK/src/h2/mod.rs",
                              "Nebula-Kernel/Source/EUK/src/h2/nebula_adapter.rs",
                              "Nebula-Kernel/Source/EUK/scripts/audit_h5.py"}
                             if head in {"nebula/euk-h2-memory-adapter-2026-12-21",
                                         "nebula/d5-address-space-contract-adapter-2026-12-21",
                                         "nebula/omni-address-space-contract-adapter-2026-12-21",
                                         "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21",
                                         "nebula/euk-d5-paging-contract-integration-2026-12-21"} else set())
    omni_memory_adapter_paths = ({"Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_memory.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/frames.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs"}
                                 if head in {"nebula/omni-frame-provider-adapter-2026-12-21",
                                             "nebula/memory-physical-access-bridge-2026-12-21",
                                             "nebula/d5-address-space-contract-adapter-2026-12-21",
                                             "nebula/omni-address-space-contract-adapter-2026-12-21",
                                             "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21",
                                             "nebula/euk-d5-paging-contract-integration-2026-12-21"} else set())
    d5_memory_adapter_paths = ({"Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
                                "Nebula-Kernel/Source/EUK/src/d5/address_space.rs"}
                               if head in {"nebula/d5-address-space-contract-adapter-2026-12-21",
                                           "nebula/omni-address-space-contract-adapter-2026-12-21",
                                           "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21",
                                           "nebula/euk-d5-paging-contract-integration-2026-12-21"} else set())
    interrupt_contract_paths = ({"Nebula-Kernel/Core/Interrupts/Cargo.toml",
                                  "Nebula-Kernel/Core/Interrupts/src/lib.rs",
                                  "Nebula-Kernel/Source/EUK/src/kernel.rs",
                                  "Nebula-Kernel/Source/EUK/src/idt.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
                                  ".github/workflows/nebula-consolidation.yml",
                                  "Nebula-Kernel/Source/EUK/src/frame.rs",
                                  "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/report.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/arch/x86_64/isr.S",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/gen_isr.py",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/check_asm.py",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/idt_tests.rs",
                                  "Nebula-Kernel/Source/EUK/src/i2/pic.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/timer.rs",
                                  "Nebula-Kernel/Core/Interrupts/src/pic.rs",
                                  "Nebula-Kernel/Source/EUK/src/pic.rs",
                                  "Nebula-Kernel/Core/Interrupts/src/controller.rs",
                                  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs"}
                                 if head in {"nebula/shared-exception-metadata-contract-2026-12-21",
                                             "nebula/shared-trap-frame-abi-2026-12-21",
                                             "nebula/shared-pic-controller-contract-2026-12-21"} else set())
    # This narrowly scoped repair branch fixes the shared interrupt/memory adapters,
    # their OMNI consumers, and the hosted validation harness. Keep the exception tied
    # to this exact branch so unrelated changes cannot broaden the F5/F6 delivery scope.
    ci_repair_paths = ({
        "Nebula-Kernel/Core/Interrupts/src/controller.rs",
        "Nebula-Kernel/Core/Interrupts/src/lib.rs",
        "Nebula-Kernel/Core/Interrupts/src/pic.rs",
        "Nebula-Kernel/Core/Memory/src/contract.rs",
        "Nebula-Kernel/Source/EUK/scripts/test.py",
        "Nebula-Kernel/Source/EUK/scripts/j3_common.py",
        "Nebula-Kernel/Source/EUK/scripts/j2_common.py",
        "Nebula-Kernel/Source/EUK/scripts/test_g4.py",
        "Nebula-Kernel/Source/EUK/scripts/test_g5.py",
        "Nebula-Kernel/Source/EUK/scripts/mission_f_check.py",
        "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
        "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
        "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/src/txmap.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/tests/txmap.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/src/lib.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/report.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
    } if head in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"} else set())
    # The Package Manager PR adds a hosted quality build and seven reviewed
    # package-manager files. They do not alter GUARDIAN F5/F6 code or policy.
    package_manager_paths = ({
        ".github/actions/quality/action.yml",
        "Userland/PackageManager/CMakeLists.txt",
        "Userland/PackageManager/include/exile/pkg/package_manager.hpp",
        "Userland/PackageManager/include/exile/pkg/sha256.hpp",
        "Userland/PackageManager/src/epkg_main.cpp",
        "Userland/PackageManager/src/package_manager.cpp",
        "Userland/PackageManager/src/sha256.cpp",
        "Userland/PackageManager/tests/package_manager_tests.cpp",
    } if head == "feat/package-manager-core-2026-12-26" else set())
    rootfs_delivery_paths = ({
        ".github/actions/image/action.yml",
        ".github/actions/test/action.yml",
        "Userland/RootFS/README.md",
        "Userland/RootFS/build.sh",
        "Userland/RootFS/etc/os-release",
        "Userland/RootFS/etc/fstab",
        "Userland/RootFS/etc/motd",
        "Userland/RootFS/bin/README",
        "Userland/RootFS/sbin/README",
        "Userland/RootFS/var/README",
    } if head == "delivery/nebula-disk-rootfs-2026-12-29" else set())
    fat32_rootfs_paths = ({
        ".github/actions/test/action.yml",
        "Userland/RootFS/build.sh",
        "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/native-rootfs.txt",
        "Userland/Boot/init.S",
    } if head == "delivery/nebula-rootfs-native-file-io-2026-12-30" else set())
    native_userland_paths = ({
        ".github/actions/kernel-build/action.yml",
        ".github/actions/userland/action.yml",
        ".github/actions/image/action.yml",
        ".github/actions/test/action.yml",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
    } if head == "delivery/native-userland-rootfs-2026-12-28" else set())
    native_userland_prefixes = (("Userland/Boot/",) if head == "delivery/native-userland-rootfs-2026-12-28" else ())
    ata_probe_paths = ({
        "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt"
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/native-rootfs.txt",
            "Userland/Boot/init.S",,
    } if head == "delivery/nebula-mbr-fat32-probe-2026-12-29" else set())
    allowed = (consolidation_paths | boot_profile_paths | memory_contract_paths | memory_adapter_paths | omni_memory_adapter_paths | d5_memory_adapter_paths | nebula_paths | F5_PATHS | F6_PATHS | PHASE1_PATHS | K2_PATHS | K3_PATHS | K5_PATHS | I1_PATHS | K4_PATHS | K_SERVICE_PATHS | K6_PATHS | K7_PATHS | J5_VALIDATION_PATHS | NATIVE_BUILD_TOOLCHAIN_PATHS | NEBULA_CONFORMANCE_PATHS | inventory_paths | interrupt_contract_paths | ci_repair_paths | package_manager_paths | native_userland_paths | rootfs_delivery_paths | fat32_rootfs_paths | ata_probe_paths)
    unexpected = sorted(p for p in set(changed) - allowed if not any(p.startswith(x) for x in (K3_PREFIXES | K2_PREFIXES | set(native_userland_prefixes))))
    if unexpected:
        raise SystemExit("unauthorized F5/F6 path(s): " + ", ".join(unexpected))
    # F6's complete inventory is mandatory on an F6 delivery, not on every
    # unrelated PR that updates this shared audit for a downstream phase.
    f6_deliverables = F6_PATHS - {
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
        ".github/workflows/nebula-consolidation.yml",
        "Nebula-Kernel/scripts/audit_legacy_retirement.py",
    }
    # Only enforce the historical F6 bundle when an F6 deliverable itself is
    # part of this PR. Maintenance/retirement changes do not recreate F6.
    if set(changed) & f6_deliverables:
        missing = sorted(f6_deliverables - set(changed))
        if missing:
            raise SystemExit("missing F6 deliverable(s): " + ", ".join(missing))

    expected = {"error.rs", "gate.rs", "mod.rs", "tests.rs"}
    actual = {p.name for p in (SRC / "guardian_f5").glob("*.rs")}
    if actual != expected:
        raise SystemExit(f"unexpected F5 source inventory: {sorted(actual)}")

    a2_module = (SRC / "guardian_a2" / "mod.rs").read_text(encoding="utf-8")
    if not re.search(r"#\[cfg\(test\)\]\s+mod host_adapter;", a2_module):
        raise SystemExit("A2 host adapter must remain cfg(test)-only")

    for module in ("guardian", "guardian_a2", "guardian_b", "guardian_c",
                   "guardian_d", "guardian_e", "guardian_f", "guardian_f5", "guardian_a3", "guardian_a4", "guardian_a5"):
        directory = SRC / module
        if not directory.is_dir():
            raise SystemExit(f"missing security module: {module}")
        for source in directory.rglob("*.rs"):
            if source.name == "tests.rs":
                continue
            if module == "guardian_a2" and source.name == "host_adapter.rs":
                continue  # This adapter is declared under cfg(test) only.
            text = source.read_text(encoding="utf-8")
            code = re.sub(r"//[^\n]*|/\*[\s\S]*?\*/", "", text)
            if re.search(r"\bunsafe\b|\b(?:std|alloc)::", code):
                raise SystemExit(f"forbidden unsafe/std/alloc token in {source.relative_to(ROOT)}")

    kernel = (SRC / "kernel.rs").read_text(encoding="utf-8")
    if "guardian_f5::" in kernel:
        raise SystemExit("F5 must not be invoked by the default kernel boot path")
    if not re.search(r"#\[cfg\(euk_guardian_f5\)\][\s\S]{0,120}mod guardian_f5;", kernel):
        raise SystemExit("F5 declaration is not explicitly cfg-gated")
    if "guardian_f6" in kernel:
        raise SystemExit("F6 validation must not add a production boot module")

    # GUARDIAN F6 validation now runs through the consolidated pipeline; the
    # retired standalone guardian-f6.yml workflow is intentionally absent.
    workflow = (REPO / ".github/workflows/pipeline.yml").read_text(encoding="utf-8")
    if "permissions:" not in workflow or "contents: read" not in workflow:
        raise SystemExit("F6 workflow must use read-only repository permissions")
    if "continue-on-error" in workflow or "|| true" in workflow:
        raise SystemExit("F6 workflow must not mask validation failures")

    print("GUARDIAN F6 scope, dependency, no_std, and boot-boundary audit passed")

if __name__ == "__main__":
    main()
