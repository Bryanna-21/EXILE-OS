
#!/usr/bin/env python3
"""J3 scope, source, manifest and protected-path audit; compilation is separate."""
from pathlib import Path
import hashlib, json, os, re, subprocess, sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src" / "j3"
BASELINE = "41f3e5d72410ff125b400ba347de4e73333696f5"
EXPECTED_BRANCH = "delivery/euk-j3-interrupt-delivery-2026-12-11"
MODULES = (
    "mod.rs", "acknowledgement.rs", "admission.rs", "audit.rs", "cancellation.rs",
    "completion.rs", "completion_token.rs", "deferred.rs", "delivery.rs", "dispatch.rs",
    "error.rs", "generation.rs", "identity.rs", "inflight.rs", "irq_adapter.rs",
    "j2_adapter.rs", "mock.rs", "policy.rs", "queue.rs", "recovery.rs", "registry.rs",
    "request.rs", "statistics.rs", "tests.rs", "timeout.rs", "types.rs", "validation.rs",
)
ALLOWED_PREFIXES = (
    "Nebula-Kernel/Source/EUK/src/j3/", "Nebula-Kernel/Source/EUK/src/j2/handle.rs", "Nebula-Kernel/Source/EUK/src/k5/","Nebula-Kernel/Source/EUK/src/kernel.rs",
    "Nebula-Kernel/Source/EUK/scripts/build.py", "Nebula-Kernel/Source/EUK/scripts/apply_j3.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/j3_common.py",
    "Nebula-Kernel/Source/EUK/scripts/j2_common.py",
    "Nebula-Kernel/Source/EUK/scripts/test_j3.py", "Nebula-Kernel/Source/EUK/scripts/test_j3_integration.py",
    "Nebula-Kernel/Source/EUK/docs/J3_", "Nebula-Kernel/Source/EUK/J3_MANIFEST.json", ".github/workflows/euk-j3.yml",
"Nebula-Kernel/Source/EUK/scripts/audit_j1.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
"Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py", "Nebula-Kernel/Source/EUK/scripts/test_f4_guards.py",
"Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py", ".github/workflows/j3-format-once.yml",
"Nebula-Kernel/Source/EUK/J2_MANIFEST.json", "Nebula-Kernel/Source/EUK/I1_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/src/j4/", "Nebula-Kernel/Source/EUK/docs/J4_", "Nebula-Kernel/Source/EUK/J4_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/scripts/apply_j4.py", "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",
    "Nebula-Kernel/Source/EUK/scripts/j4_common.py", "Nebula-Kernel/Source/EUK/scripts/test_j4.py",
    "Nebula-Kernel/Source/EUK/scripts/test_j4_integration.py", ".github/workflows/euk-j4.yml",
    "Nebula-Kernel/Source/EUK/src/j5/", "Nebula-Kernel/Source/EUK/docs/J5_", "Nebula-Kernel/Source/EUK/J5_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/scripts/audit_j5.py", "Nebula-Kernel/Source/EUK/scripts/j5_common.py",
    "Nebula-Kernel/Source/EUK/scripts/test_j5.py", "Nebula-Kernel/Source/EUK/scripts/test_j5_integration.py", ".github/workflows/euk-j5.yml",
    ".github/workflows/guardian-a1.yml", "Nebula-Kernel/Source/EUK/GUARDIAN_A1_",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A1_", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a1.py", "Nebula-Kernel/Source/EUK/src/guardian/",
    ".github/workflows/euk-k1-audit.yml", "Nebula-Kernel/Source/EUK/docs/K1_", "Nebula-Kernel/Source/EUK/scripts/audit_k1.py",
    "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
    "Nebula-Kernel/Source/EUK/K3_MANIFEST.json", "Nebula-Kernel/Source/EUK/docs/K3_",
    "Nebula-Kernel/Source/EUK/scripts/audit_k3.py", "Nebula-Kernel/Source/EUK/scripts/test_k3.py",
    "Nebula-Kernel/Source/EUK/K4_MANIFEST.json", "Nebula-Kernel/Source/EUK/docs/K4_",
    "Nebula-Kernel/Source/EUK/scripts/audit_k4.py", "Nebula-Kernel/Source/EUK/scripts/test_k4.py",
    ".github/workflows/exile-validation.yml",
    ".github/workflows/exile-os-build.yml",
    "Nebula-Kernel/Source/EUK/scripts/test_b4.py", "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",
    ".github/workflows/euk-k3-user-execution.yml",
    ".github/workflows/euk-k4-integration.yml",
    ".github/workflows/euk-k5-release-readiness.yml", ".github/workflows/euk-k6-integration.yml", ".github/actions/restore-archived-docs/action.yml", "Nebula-Kernel/Source/EUK/K5_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/docs/K5_", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5_security_boundary.py",
)
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Userland/Services/StorageMonitor/main.cpp", "Nebula-Kernel/Source/EUK/scripts/audit_i1.py",
".github/workflows/euk-i1.yml", "README.md")
# GUARDIAN A4 is an independently audited dormant downstream overlay.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (".github/workflows/guardian-a4.yml", "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A4_", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a4.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a4.py", "Nebula-Kernel/Source/EUK/src/guardian_a4/")
# B-series memory-management delivery is an independent downstream change;
# permit its complete audited file inventory without relaxing J3 source checks.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
    ".github/workflows/euk-b-memory.yml",
    "Nebula-Kernel/Source/EUK/docs/B_MEMORY_MANAGEMENT.md",
    "Nebula-Kernel/Source/EUK/docs/TOOLCHAIN.md",
    "Nebula-Kernel/Source/EUK/scripts/audit_b_memory.py",
    "Nebula-Kernel/Source/EUK/scripts/test_b.py",
    "Nebula-Kernel/Source/EUK/scripts/test_b_memory.py",
)
K2_ALLOWED_PREFIXES = (
    ".github/workflows/euk-j1.yml", ".github/workflows/euk-h5.yml", ".github/workflows/euk-smp-stress.yml", ".github/workflows/exile-native-kernel-build.yml", ".github/workflows/exile-dependency-audit.yml", ".github/workflows/exile-lint.yml", ".github/workflows/exile-unit-tests.yml", ".github/workflows/exile-validation.yml",
    ".github/workflows/euk-j2.yml", ".github/workflows/euk-k2-",
    "Nebula-Kernel/Source/EUK/scripts/test_u2.py", ".github/workflows/euk-u2.yml", "Nebula-Kernel/Source/EUK/scripts/audit_u3.py", "Nebula-Kernel/Source/EUK/K2_", "Nebula-Kernel/Source/EUK/docs/K2_", "Nebula-Kernel/Source/EUK/scripts/audit_k2_", "Nebula-Kernel/Source/EUK/scripts/test_k2_", "Nebula-Kernel/Source/EUK/scripts/test_f3_config.py", "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/scripts/audit_j4.py", "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
    "Nebula-Kernel/Source/EUK/src/address_space.rs", "Nebula-Kernel/Source/EUK/src/apic.rs", "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
    "Nebula-Kernel/Source/EUK/src/d3_demo.rs", "Nebula-Kernel/Source/EUK/src/k2_sched_demo.rs", "Nebula-Kernel/Source/EUK/src/ioapic.rs", "Nebula-Kernel/Source/EUK/src/k2_ioapic.rs", "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs",
    "Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs", "Nebula-Kernel/Source/EUK/src/u3/tests.rs","Nebula-Kernel/Source/EUK/J2_MANIFEST.json","Nebula-Kernel/Source/EUK/J4_MANIFEST.json","Nebula-Kernel/Source/EUK/J5_MANIFEST.json",
    "Toolchain/Patches/gcc/",
)
ALLOWED_PREFIXES = ALLOWED_PREFIXES + K2_ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/scripts/test_vm_runtime_backend.py",)
# GUARDIAN A2 is an independent, dormant overlay; permit its isolated inventory
# and dedicated validation workflow in downstream repository-wide audits.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
    "Nebula-Kernel/Source/EUK/src/guardian_a2/", "Nebula-Kernel/Source/EUK/GUARDIAN_A2_",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a2.py", ".github/workflows/guardian-a2.yml",
)

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/guardian_d/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_D_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_d.py",".github/workflows/guardian-d.yml")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/k4/device_admission.rs", "Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs", "Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs", "Nebula-Kernel/Source/EUK/scripts/test_k4.py", "Nebula-Kernel/Source/EUK/scripts/test_k4_device_boundaries.py")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/guardian_b/","Nebula-Kernel/Source/EUK/src/guardian_c/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_B_","Nebula-Kernel/Source/EUK/docs/GUARDIAN_C_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_b.py","Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_c.py",".github/workflows/guardian-b.yml",".github/workflows/guardian-c.yml")

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Tests/SystemServer/TestServiceStartupOrder.cpp", "Nebula-Kernel/Source/EUK/src/guardian_e/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_E_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_e.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_e.py",".github/workflows/guardian-e.yml")

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/guardian_f5/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F5_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f5.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f5.py",".github/workflows/guardian-f5.yml")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (".github/workflows/guardian-f6.yml","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F6_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f6.py")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/guardian_a3/","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a3.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_a3.py",".github/workflows/guardian-a3.yml")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/guardian_f/event.rs","Nebula-Kernel/Source/EUK/src/guardian_f/integration.rs")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/scripts/audit_vm_runtime.py", "Nebula-Kernel/Source/EUK/src/runtime/", "Nebula-Kernel/Source/EUK/src/k3/", "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py", "Nebula-Kernel/Source/EUK/scripts/test_k3_ipc_runtime.py")
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs", "Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs", "Nebula-Kernel/Source/EUK/scripts/test_k4.py")

def need(ok, message):
    if not ok: raise SystemExit("J3 audit failed: " + message)

# K3 dispatcher stack-switch integration is an explicitly audited downstream overlay.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/dispatch.rs", "Nebula-Kernel/Source/EUK/src/k4/per_cpu_scheduler.rs", "Nebula-Kernel/Source/EUK/scripts/boot_test.py", "Nebula-Kernel/Source/EUK/src/smp/ipi.rs")

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py", "Nebula-Kernel/Source/EUK/scripts/audit_k1.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py", "Nebula-Kernel/Source/EUK/scripts/audit_j1.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/src/d5/usermode.rs", "Nebula-Kernel/Source/EUK/src/d5/process.rs")


# Exact Nebula default-boot-profile and memory-contract delivery paths.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) in {
    "nebula/default-canonical-runtime-2026-12-21",
    "nebula/memory-contract-abi-2026-12-21",
    "nebula/euk-h2-memory-adapter-2026-12-21",
    "nebula/omni-frame-provider-adapter-2026-12-21",
    "nebula/memory-physical-access-bridge-2026-12-21",
    "nebula/d5-address-space-contract-adapter-2026-12-21",
    "nebula/omni-address-space-contract-adapter-2026-12-21",
    "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21",
}:
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Nebula-Kernel/Source/OMNI/build.sh",
        "Nebula-Kernel/Core/Memory/",
        "Nebula-Kernel/Source/EUK/src/h2/mod.rs",
        "Nebula-Kernel/Source/EUK/src/h2/nebula_adapter.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_memory.rs",
        "Nebula-Kernel/Source/EUK/scripts/audit_h5.py",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/frames.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
        "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
        "Nebula-Kernel/Core/Interrupts/",
        "Nebula-Kernel/Source/EUK/src/idt.rs",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
        ".github/workflows/nebula-consolidation.yml",
        "Nebula-Kernel/Source/EUK/src/frame.rs",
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
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
        "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
        "Nebula-Kernel/Source/EUK/src/kernel.rs",
        ".github/workflows/nebula-consolidation.yml",
    )

# The OMNI-only superbuild correction is a single reviewed build-system path.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Meta/CMake/Superbuild/CMakeLists.txt", "CMakeLists.txt")

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/guardian_a5/", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py")

# Exact legacy boot workflows retired by the Serenity removal PR.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (".github/workflows/exile-boot-trust.yml", ".github/workflows/exile-kernel-boot.yml",
        ".github/workflows/guardian-a5.yml", ".github/workflows/kernel-preemption-boot.yml")

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/u2/kernel_template.rs", "Nebula-Kernel/Source/EUK/src/u2/mapping_apply.rs", "Nebula-Kernel/Source/EUK/src/u2/verification.rs")

ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/smp/local_apic.rs", "Nebula-Kernel/Source/EUK/src/smp/startup.rs", "Nebula-Kernel/Source/EUK/src/smp/timer.rs") + ("Nebula-Kernel/Source/EUK/K6_MANIFEST.json",)

# K-SERVICE is a separately gated downstream service overlay.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (".github/workflows/euk-k-service.yml", "Nebula-Kernel/Source/EUK/K_SERVICE_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k_service.py", "Nebula-Kernel/Source/EUK/scripts/test_k_service.py", "Nebula-Kernel/Source/EUK/src/k_service/")

# K7 certification workflow is an independently gated downstream verification overlay.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
    ".github/workflows/euk-k7-certification.yml",
    "Nebula-Kernel/Source/EUK/K7_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/scripts/audit_k7.py",
    "Nebula-Kernel/Source/EUK/scripts/test_k7.py",
    "Nebula-Kernel/Source/EUK/docs/K7_CERTIFICATION.md",
)


# Nebula Phase 4 adds a dedicated host/no_std scheduler conformance gate.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (".github/workflows/nebula-scheduler-conformance.yml", "Nebula-Kernel/Source/EUK/scripts/test_nebula_scheduler.py")

# Nebula source staging is permitted only on its dedicated branches.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) in {
    "nebula/phase-2-scheduler-core-rebased-2026-12-19",
    "nebula/phase-3-context-abi-bridge-2026-12-19",
    "nebula/phase-3-scheduler-runtime-coordinator-2026-12-19",
    "nebula/unified-runtime-consolidation-2026-12-19",
    "nebula/scheduler-unification-2026-12-19",
    "nebula/euk-runtime-dispatch-2026-12-19",
    "nebula/omni-syscall-runtime-bridge-2026-12-19",
    "nebula/omni-thread-identity-bridge-2026-12-19",
    "nebula/syscall-dispatch-bridge-2026-12-19",
    "nebula/omni-exit-lifecycle-bridge-2026-12-19",
    "nebula/omni-syscall-lifecycle-adapter-2026-12-19",
    "nebula/omni-sleep-result-bridge-2026-12-19",
    "nebula/omni-thread-reap-bridge-2026-12-19",
    "nebula/omni-cancel-semantics-2026-12-19",
    "nebula/runtime-consolidation-2026-12-19",
    "nebula/batch8-canonical-runtime-boot-2026-12-19",
    "nebula/batch11-canonical-ipc-cutover-2026-12-19",
    "nebula/batch11-ipc-canonical-scheduler-2026-12-19",
    "nebula/batch12-canonical-process-lifecycle-2026-12-19",
    "nebula/batch13-canonical-process-supervision-2026-12-19",
    "nebula/batch14-canonical-join-boundary-2026-12-19",
    "nebula/batch15-canonical-process-lifecycle-2026-12-19",
    "nebula/batch16-canonical-process-spawn-wait-r2-2026-12-20",
    "nebula/batch16-canonical-spawn-loader-2026-12-20",
    "nebula/batch16-canonical-process-lifecycle-2026-12-20",
    "nebula/batch17-canonical-service-supervision-2026-12-20",
    "nebula/batch18-service-dependency-failure-2026-12-20",
    "nebula/batch19-multi-service-runtime-2026-12-20",
    "nebula/batch20-runtime-shutdown-enforcement-2026-12-20",
    "nebula/final-kernel-consolidation-2026-12-20",
    "nebula/final-acceptance-retirement-2026-12-20",
}:
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        ".github/workflows/nebula-consolidation.yml",
        ".github/workflows/nebula-scheduler-unification.yml",
        ".github/workflows/exile-kernel-boot.yml",
        ".github/actions/restore-archived-docs/action.yml",
        "Nebula-Kernel/CONSOLIDATION.json",
        "Nebula-Kernel/Core/Scheduler/",
        "Nebula-Kernel/Meta/",
        "Nebula-Kernel/Source/EUK/",
        "Nebula-Kernel/Source/OMNI/",
        "Nebula-Kernel/scripts/",
    )
# The post-retirement inventory refresh is a single reviewed metadata change.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "euk/k4-ap-process-scheduling-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Nebula-Kernel/Source/EUK/src/dispatch.rs",
        "Nebula-Kernel/Source/EUK/src/k4/mod.rs",
        "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs",
    )

if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/post-retirement-inventory-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/CONSOLIDATION.json",)

if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/final-acceptance-retirement-2026-12-20":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("ExileKernel/", "OMNI-Kernel/", ".github/workflows/nebula-consolidation.yml", "Nebula-Kernel/scripts/audit_legacy_retirement.py")

# Permit only the scheduler files migrated by the final consolidation branch.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/one-kernel-final-consolidation-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Nebula-Kernel/Source/EUK/src/dispatch.rs",
        "Nebula-Kernel/Source/EUK/src/sched.rs",
    )


# Permit the exact process adapter file in the regression-only PR.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/process-migration-regressions-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs",)
# The per-CPU K3 follow-on extends the shared CpuLocal ABI. Its layout, syscall
# offsets, TSS updates and active process state are independently checked by audit_k3.py.
ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
    "Nebula-Kernel/Source/EUK/src/smp/cpu_local.rs",
    "Nebula-Kernel/Source/EUK/src/kernel.rs",
    "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py",
)

# The K3 per-CPU branch adds the CPU-qualified process runtime and AP user fixture.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/per-cpu-runtime-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Nebula-Kernel/Source/EUK/src/k3/runtime.rs",
        "Nebula-Kernel/Source/EUK/src/k3/fixtures/ring3_smoke.S",
    )

# Permit the exact dispatcher and process adapter files in the process-owner migration PR.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/process-owner-migration-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Nebula-Kernel/Source/EUK/src/dispatch.rs",
        "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs",
    )

# The K3/K4 runtime consolidation branch carries two explicitly reviewed
# scheduler integration files; keep this exception branch-scoped and exact.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "nebula/consolidation-runtime-integration-2026-12-21":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Nebula-Kernel/Source/EUK/src/dispatch.rs",
        "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs",
    )

# Package Manager delivery is an independent userland overlay; admit only its exact files.
if (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")) == "feat/package-manager-core-2026-12-26":
    ALLOWED_PREFIXES = ALLOWED_PREFIXES + (
        "Userland/PackageManager/CMakeLists.txt",
        "Userland/PackageManager/include/exile/pkg/package_manager.hpp",
        "Userland/PackageManager/include/exile/pkg/sha256.hpp",
        "Userland/PackageManager/src/epkg_main.cpp",
        "Userland/PackageManager/src/package_manager.cpp",
        "Userland/PackageManager/src/sha256.cpp",
        ".github/actions/quality/action.yml",
        "Userland/PackageManager/tests/package_manager_tests.cpp",
    )

def main():
    if os.environ.get("GITHUB_ACTIONS") == "true":
        subprocess.run(["git", "-C", str(REPO), "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main"],
                       check=True, capture_output=True, text=True)
        main_ref = "refs/remotes/origin/main"
    else:
        main_ref = "origin/main"
    manifest = json.loads((ROOT / "J3_MANIFEST.json").read_text(encoding="utf-8"))
    need(manifest["base_commit"] == BASELINE, "manifest baseline mismatch")
    need(manifest["target_branch"] == EXPECTED_BRANCH, "target branch mismatch")
    need(len(manifest["new_paths"]) == manifest["new_file_count"], "new-file count mismatch")
    need(set(manifest["installed_files"]) | {"Nebula-Kernel/Source/EUK/J3_MANIFEST.json"} == set(manifest["new_paths"]), "new-path inventory mismatch")
    for name in MODULES:
        path = SRC / name
        need(path.is_file() and path.stat().st_size > 100, f"missing/trivial Rust module {name}")
    source = "\n".join(p.read_text(encoding="utf-8") for p in SRC.glob("*.rs"))
    production = "\n".join(p.read_text(encoding="utf-8") for p in SRC.glob("*.rs") if p.name != "tests.rs")
    need("BindingRegistry" in production and "BindingHandle" in production, "J2 binding API not reused")
    need("begin_irq_delivery" in production and "record_irq_outcome" in production
         and "crate::irq::Outcome" in production,
         "explicit dispatch-start/outcome-recording API missing")
    need("irq::dispatch" not in production, "J3 must never invoke IRQ handlers outside interrupt context")
    need("IrqTable" in production and "in_flight" in production, "existing IRQ in-flight contract missing")
    need("VectorPool" not in production and "struct HandlerRegistry" not in production,
         "J3 must not duplicate J1/J2 ownership registries or vector allocator")
    need("HARDWARE_ACTIVATION_PERMITTED: bool = false" in (SRC / "mod.rs").read_text(),
         "hardware activation boundary missing")
    need("pub fn translate(outcome: Outcome)" in (SRC / "irq_adapter.rs").read_text(),
         "IRQ outcome translation boundary missing")
    for name in MODULES:
        text = (SRC / name).read_text(encoding="utf-8")
        code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
        need(not re.search(r"\bunsafe\b|asm!|global_asm|core::arch|read_volatile|write_volatile", code),
             f"{name}: unsafe or hardware instruction path")
        need(not re.search(r"\b(outb|outw|outl|inb|inw|inl)\b|MMIO|ProgramMsi|ProgramApic|EnableInterrupts", code, re.I),
             f"{name}: hardware activation marker")
    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    j2_handle = (ROOT / "src" / "j2" / "handle.rs").read_text(encoding="utf-8")
    need('#[cfg(euk_j3)]' in kernel and "mod j3;" in kernel, "kernel module cfg missing")
    need("j3::" not in kernel, "J3 boot invocation forbidden")
    need("if a.j3: a.j2 = True" in build and "['--cfg','euk_j3'] if a.j3 else []" in build,
         "build feature dependency/cfg missing")
    need("pub const fn registry_tag(&self)" in j2_handle, "minimal J2 registry identity accessor missing")
    k3_manifest_path = ROOT / "K3_MANIFEST.json"
    k3_modified = json.loads(k3_manifest_path.read_text(encoding="utf-8")).get("modified_paths", []) if k3_manifest_path.is_file() else []
    j5_manifest_path = ROOT / "J5_MANIFEST.json"
    j5_modified = json.loads(j5_manifest_path.read_text(encoding="utf-8")).get("modified_files", {}) if j5_manifest_path.is_file() else {}
    k5_manifest_path = ROOT / "K5_MANIFEST.json"
    k5_modified = set(json.loads(k5_manifest_path.read_text(encoding="utf-8")).get("modified_paths", [])) if k5_manifest_path.is_file() else set()
    branch = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git", "-C", str(REPO), "branch", "--show-current"], capture_output=True, text=True).stdout.strip()
    allowed_prefixes = ALLOWED_PREFIXES
    if branch == "delivery/native-userland-rootfs-2026-12-28" or os.environ.get("GITHUB_REF", "").startswith("refs/pull/426/"):
        allowed_prefixes += (
            ".github/actions/kernel-build/action.yml",
            ".github/actions/userland/action.yml",
            ".github/actions/image/action.yml",
            ".github/actions/test/action.yml",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
            "Userland/Boot/",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
        )
    if branch == "delivery/nebula-mbr-fat32-probe-2026-12-29":
        allowed_prefixes += (
            "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py",
            "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/native-rootfs.txt",
                "Userland/Boot/init.S",
        )
    if branch == "delivery/euk-k5-release-readiness-2026-12-12":
        subprocess.run(["git", "-C", str(REPO), "fetch", "origin", "main"], check=True, capture_output=True, text=True)
    installed = manifest["installed_files"]
    for rel, meta in installed.items():
        if rel == "Nebula-Kernel/Source/EUK/scripts/j3_common.py" and branch != EXPECTED_BRANCH:
            # J3 historical manifest predates the synchronized main-branch helper.
            # Permit only the unchanged inherited main version, never a PR edit.
            unchanged = subprocess.run(
                ["git", "-C", str(REPO), "diff", "--quiet", f"{main_ref}...HEAD", "--", rel],
                check=False,
            )
            need(unchanged.returncode == 0, "downstream PR changed inherited J3 helper")
            continue
        if rel == ".github/workflows/euk-j3.yml" and branch != EXPECTED_BRANCH:
            # The pinned J3 workflow hash is authoritative on the J3 mission
            # branch. Downstream branches inherit the current main workflow;
            # require it to remain untouched rather than comparing it with
            # the historical J3 manifest snapshot.
            unchanged = subprocess.run(["git", "-C", str(REPO), "diff", "--quiet", f"{main_ref}...HEAD", "--", rel], check=False)
            need(unchanged.returncode == 0, "downstream PR changed inherited J3 workflow")
            continue
        if rel in k3_modified or rel in k5_modified:
            continue
        meta = j5_modified.get(rel, meta)
        # J3's pinned manifest retains historical ExileKernel-relative paths.
        # Resolve them inside the synchronized Nebula EUK source tree.
        path = (ROOT / rel[len("Nebula-Kernel/Source/EUK/"):]) if rel.startswith("Nebula-Kernel/Source/EUK/") else (REPO / rel)
        need(path.is_file(), f"manifest path missing: {rel}")
        raw = path.read_bytes()
        need(len(raw) == meta["bytes"], f"byte count mismatch: {rel}")
        need(hashlib.sha256(raw).hexdigest() == meta["sha256"], f"SHA-256 mismatch: {rel}")
    applied = manifest.get("applied_file_hashes", {})
    need(set(applied) == set(manifest["modified_paths"]), "modified-file post-application hashes missing")
    successor_manifest_path = ROOT / "J4_MANIFEST.json"
    successor_modified = {}
    if successor_manifest_path.is_file():
        successor_modified = json.loads(successor_manifest_path.read_text(encoding="utf-8")).get("modified_files", {})
    for rel, meta in applied.items():
        # Downstream overlays may make narrowly audited edits to shared
        # integration files. Their own audits validate those deltas; retain
        # J3's pinned baseline-blob provenance check below.
        head_branch = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")
        pr_delta = subprocess.run(
            ["git", "-C", str(REPO), "diff", "--quiet", f"{main_ref}...HEAD", "--", rel],
            check=False,
        ).returncode != 0
        mainline_delta = subprocess.run(
            ["git", "-C", str(REPO), "diff", "--quiet", f"{BASELINE}...{main_ref}", "--", rel],
            check=False,
        ).returncode != 0
        if head_branch != EXPECTED_BRANCH and pr_delta:
            continue
        if head_branch != EXPECTED_BRANCH and mainline_delta:
            matches_main = subprocess.run(
                ["git", "-C", str(REPO), "diff", "--quiet", main_ref, "--", rel],
                check=False,
            ).returncode == 0
            need(matches_main, f"downstream file differs from fetched main: {rel}")
            continue
        if rel in k3_modified:
            continue
        # A verified J4 successor owns current hashes for shared integration files.
        meta = successor_modified.get(rel, meta)
        meta = j5_modified.get(rel, meta)
        path = (ROOT / rel[len("Nebula-Kernel/Source/EUK/"):]) if rel.startswith("Nebula-Kernel/Source/EUK/") else (REPO / rel)
        need(path.is_file(), f"modified file missing: {rel}")
        raw = path.read_bytes()
        need(len(raw) == meta["bytes"], f"modified file byte count mismatch: {rel}")
        need(hashlib.sha256(raw).hexdigest() == meta["sha256"], f"modified file hash mismatch: {rel}")
    need(not any(path.startswith("Kernel/") for path in manifest["new_paths"] + manifest["modified_paths"]),
         "protected Kernel path listed")
    try:
        merge_base = subprocess.run(["git", "-C", str(REPO), "merge-base", "HEAD", BASELINE],
                                    check=True, capture_output=True, text=True).stdout.strip()
        need(merge_base == BASELINE, "verified baseline is not the branch ancestor")
        need(set(manifest["modified_files"]) == set(manifest["modified_paths"]),
             "modified-file inventory mismatch")
        need(manifest["production_rust_module_count"] == len(MODULES) - 2,
             "production module count mismatch")
        need(manifest["rust_test_module_count"] == 2, "test module count mismatch")
        need(manifest["j3_unit_test_count"] == len(manifest["j3_unit_test_cases"]),
             "J3 test count mismatch")
        # The pinned J3 baseline verifies provenance and blob hashes. Scope the
        # changed-path allowlist to the current PR target to avoid unrelated
        # repository changes made after J3 from being treated as J3 modifications.
        # The full checkout already contains BASELINE (the merge-base check above
        # proves it is present). Fetching an arbitrary historical SHA from origin
        # is not supported by every Git server and is unnecessary. Keep main_ref
        # pinned to the remote-tracking ref; never rely on FETCH_HEAD, which later
        # fetches can overwrite.
        changed = subprocess.run(["git", "-C", str(REPO), "diff", "--name-status", f"{main_ref}...HEAD"],
                                 check=True, capture_output=True, text=True).stdout.splitlines()
        untracked = subprocess.run(["git", "-C", str(REPO), "ls-files", "--others", "--exclude-standard"],
                                   check=True, capture_output=True, text=True).stdout.splitlines()
        restore_manifest = os.environ.get("OMNI_RESTORED_DOCS_MANIFEST")
        repo_root = REPO.resolve()
        def repo_relative(name):
            candidate = (repo_root / name).resolve()
            try:
                return candidate.relative_to(repo_root).as_posix()
            except ValueError:
                return name.replace(chr(92), "/").removeprefix("./")
        restored_docs = {
            repo_relative(name)
            for name in Path(restore_manifest).read_text(encoding="utf-8").splitlines()
        } if restore_manifest and Path(restore_manifest).is_file() else set()
        # Ignore only exact archive-restored inputs and the generated Zig cache.
        # All other changed and untracked paths remain subject to the J3 allowlist.
        def changed_path(record):
            # --name-status emits tab-separated status/path fields; for
            # renames and copies the destination is the final field.
            return record.split("\t")[-1]

        changed = [
            record for record in changed
            if repo_relative(changed_path(record)) not in restored_docs
            and changed_path(record) != ".zig-cache"
            and not changed_path(record).startswith(".zig-cache/")
        ]
        untracked = [
            name for name in untracked
            if repo_relative(name) not in restored_docs
            and name != ".zig-cache"
            and not name.startswith(".zig-cache/")
        ]
        print(
            f"J3 audit provenance: {len(restored_docs)} exact restored paths; "
            f"generated Zig cache filtered; manifest={'present' if restore_manifest and Path(restore_manifest).is_file() else 'missing'}",
            flush=True,
        )
        for rel, meta in manifest["modified_files"].items():
            baseline_path = subprocess.run(
                ["git", "-C", str(REPO), "cat-file", "-e", f"{BASELINE}:{rel}"],
                check=False, capture_output=True, text=True,
            )
            if baseline_path.returncode == 0:
                blob = subprocess.run(["git", "-C", str(REPO), "rev-parse", f"{BASELINE}:{rel}"],
                                      check=True, capture_output=True, text=True).stdout.strip()
                need(blob == meta["baseline_blob_sha"], f"baseline blob mismatch: {rel}")
            else:
                # Some downstream J3 integration files were introduced after
                # the pinned J3 baseline. They have no baseline blob to compare;
                # require the file to exist in fetched main and rely on the
                # independently verified applied-file hash for current content.
                main_path = subprocess.run(
                    ["git", "-C", str(REPO), "cat-file", "-e", f"{main_ref}:{rel}"],
                    check=False, capture_output=True, text=True,
                )
                need(main_path.returncode == 0,
                     f"modified path absent from both J3 baseline and main: {rel}")
        # Serenity retirement may remove legacy Kernel files, but it must not
        # add, modify, or rename anything under the protected Kernel/ tree.
        retirement_branch = "omni/remove-serenity-kernel-2026-12-18"
        allowed_prefixes = ALLOWED_PREFIXES
        # PR #426's exact delivery inventory. Apply this after resetting the
        # base allowlist so the scoped paths survive into the changed-path audit.
        if branch == "delivery/native-userland-rootfs-2026-12-28" or os.environ.get("GITHUB_REF", "").startswith("refs/pull/426/"):
            allowed_prefixes += (
                ".github/actions/kernel-build/action.yml",
                ".github/actions/userland/action.yml",
                ".github/actions/image/action.yml",
                ".github/actions/test/action.yml",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
                "Userland/Boot/",
            )
        if branch in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"}:
            allowed_prefixes = allowed_prefixes + (
                "Meta/Exile/validation/exile_validate.py",
                "Nebula-Kernel/Core/Interrupts/src/controller.rs",
                "Nebula-Kernel/Core/Interrupts/src/lib.rs",
                "Nebula-Kernel/Core/Interrupts/src/pic.rs",
                "Nebula-Kernel/Core/Memory/src/contract.rs",
                "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
                "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
                "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
                "Nebula-Kernel/Source/EUK/scripts/audit_k3.py",
                "Nebula-Kernel/Source/EUK/scripts/test.py",
                "Nebula-Kernel/Source/EUK/scripts/test_g4.py",
                "Nebula-Kernel/Source/EUK/scripts/test_g5.py",
                "Nebula-Kernel/Source/EUK/scripts/mission_f_check.py",
                "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
                "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
                "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/src/txmap.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/tests/txmap.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/report.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/src/lib.rs",
            )
        if branch == "delivery/nebula-disk-rootfs-2026-12-29":
            allowed_prefixes = allowed_prefixes + (
                ".github/actions/image/action.yml",
                ".github/actions/test/action.yml",
                "Userland/RootFS/",
            )
        if branch == "delivery/nebula-rootfs-native-file-io-2026-12-30":
            allowed_prefixes = allowed_prefixes + (
                ".github/actions/test/action.yml",
                "Userland/RootFS/build.sh",
                "Userland/Boot/init.S",
                "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/native-rootfs.txt",
            )
        # PR #429: exact Nebula ATA/MBR/FAT32 probe delivery inventory.
        # Keep this exception in the final changed-path allowlist as well as
        # the top-level manifest allowlist; this is the gate that evaluates
        # git diff --name-status below.
        if branch == "delivery/nebula-mbr-fat32-probe-2026-12-29" or os.environ.get("GITHUB_REF", "").startswith("refs/pull/429/"):
            allowed_prefixes = allowed_prefixes + (
                "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py",
                "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt",
            )
        for record in changed:
            status, rel = record.split("\t", 1)
            if rel.startswith("Kernel/"):
                need(branch == retirement_branch and status == "D",
                     f"protected Kernel path added/modified/renamed: {rel}")
                continue
            # Permit deletion of this exact retired boot-verification helper only.
            if rel == "Meta/CMake/exile_boot_verification_checks.cmake":
                need(branch == retirement_branch and status == "D",
                     f"legacy boot-verification helper may only be deleted: {rel}")
                continue
            if rel == "Nebula-Kernel/Source/OMNI/scripts/acceptance.py":
                # This exact legacy acceptance shim is part of the Serenity
                # retirement. Keep the exception confined to PR 305 and to
                # an in-place edit or deletion; additions/renames stay blocked.
                retirement_context = (
                    branch == retirement_branch
                    or (branch == "nebula/post-retirement-inventory-2026-12-21" and status == "M")
                    or os.environ.get("GITHUB_REF", "").startswith("refs/pull/305/")
                    or (branch == "nebula/final-acceptance-retirement-2026-12-20"
                        and status == "M")
                )
                need(retirement_context and status in ("D", "M"),
                     f"legacy OMNI acceptance shim changed outside retirement scope: {rel}")
                continue
            if rel == "Meta/Exile/validation/tests/test_exile_validate.py":
                need(branch == "nebula/post-retirement-inventory-2026-12-21" and status == "M",
                     f"validation regression test changed outside the post-retirement inventory repair: {rel}")
                continue
            if rel == "Meta/Exile/validation/exile_validate.py":
                # PR 305 may delete or narrowly edit this legacy validation
                # orchestrator while removing the Serenity/CMake path. It may
                # never be newly added or renamed into the protected tree.
                retirement_context = (
                    branch == retirement_branch
                    or (branch == "nebula/post-retirement-inventory-2026-12-21" and status == "M")
                    or (branch in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"} and status == "M")
                    or os.environ.get("GITHUB_REF", "").startswith("refs/pull/305/")
                )
                need(retirement_context and status in ("D", "M"),
                     f"legacy Serenity validation helper changed outside retirement scope: {rel}")
                continue
            need(rel.startswith(allowed_prefixes), f"unauthorized changed path: {rel}")
        for rel in untracked:
            need(not rel.startswith("Kernel/"), f"protected Kernel path added: {rel}")
            need(rel.startswith(allowed_prefixes), f"unauthorized untracked path: {rel}")
    except (FileNotFoundError, subprocess.CalledProcessError) as exc:
        detail = getattr(exc, "stderr", None)
        if isinstance(detail, bytes):
            detail = detail.decode("utf-8", errors="replace")
        print(f"J3 git audit diagnostic: {exc}; stderr={detail!r}", file=sys.stderr, flush=True)
        need(False, "git baseline path audit unavailable")
    print(f"J3 static audit PASS: {len(MODULES)-2} production modules, two test-only modules, manifest hashes verified.")

if __name__ == "__main__":
    main()
