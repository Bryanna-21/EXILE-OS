#!/usr/bin/env python3
"""Fail-closed K3 integration-surface and opt-in build audit; not runtime evidence."""
from pathlib import Path
import ast
import json
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent


def need(ok, message):
    if not ok:
        raise SystemExit("K3 audit FAILED: " + message)


manifest = json.loads((ROOT / "K3_MANIFEST.json").read_text(encoding="utf-8"))
expected_new = {
    "ExileKernel/src/k3/mod.rs",
    "ExileKernel/src/k3/process_manager.rs",
    "ExileKernel/src/k3/address_space_owner.rs",
    "ExileKernel/src/k3/cr3_switch.rs",
    "ExileKernel/src/k3/user_entry.rs",
    "ExileKernel/src/k3/user_fault.rs",
    "ExileKernel/src/k3/syscall_boundary.rs",
    "ExileKernel/src/k3/capability_binding.rs",
    "ExileKernel/src/k3/ipc_runtime.rs",
    "ExileKernel/src/k3/usercopy.rs",
    "ExileKernel/src/k3/process_reaper.rs",
    "ExileKernel/src/k3/return_validation.rs",
}
expected_modified = {
    ".github/workflows/euk-k3-user-execution.yml",
    "ExileKernel/K3_MANIFEST.json",
    "ExileKernel/scripts/audit_k3.py",
    "ExileKernel/scripts/test_k3.py",
    "ExileKernel/scripts/build.py",
    "ExileKernel/src/kernel.rs",
}
need(manifest["milestone"] == "K3-USER-EXECUTION", "wrong milestone")
need(manifest["status"] == "compile-integration-facade", "status must describe compile-only integration")
need(manifest["runtime_activation"] == "blocked", "runtime must remain gated")
need(set(manifest["runtime_prerequisites"]) == {"K2-MEM", "K2-TRAP", "K2-SCHED"},
     "K2 prerequisite set changed")
need(manifest["new_file_count"] == len(manifest["new_paths"]) == len(expected_new),
     "new-file inventory count mismatch")
need(set(manifest["new_paths"]) == expected_new, "new-file inventory mismatch")
need(set(manifest["modified_paths"]) == expected_modified, "modified-file inventory mismatch")
need(manifest["default_boot_path_changed"] is False, "default boot path must remain unchanged")
need(manifest["kernel_module_graph_changed"] is True, "K3 cfg module graph not recorded")

for rel in sorted(expected_new):
    path = REPO / rel
    need(path.is_file() and path.stat().st_size > 80, "missing/trivial " + rel)
    source = path.read_text(encoding="utf-8")
    need("std::" not in source and "alloc::" not in source, "std/alloc leaked into " + rel)

kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
build = (ROOT / "scripts/build.py").read_text(encoding="utf-8")
need("#[cfg(euk_k3)]" in kernel and "mod k3;" in kernel, "K3 compile gate missing")
need("k3::" not in kernel, "K3 must not be invoked by kernel boot")
need("--k3" in build and "if a.k3:" in build, "K3 build option or dependency expansion missing")
need("a.d6 = True" in build and "a.g4 = True" in build and "a.g5 = True" in build,
     "K3 must compile its D5/G4/B3/D6/G5 dependencies together")
need("euk_k3" in build, "K3 cfg not passed to rustc")
need("unsafe { space.activate() }" in (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8"),
     "CR3 activation adapter missing")
need("kernel upper-half" in (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8"),
     "CR3 activation safety precondition missing")

for rel in ("scripts/audit_k3.py", "scripts/test_k3.py"):
    ast.parse((ROOT / rel).read_text(encoding="utf-8"), filename=rel)

# Documentation is restored from EXILE-OS-DOCUMENTATION by the workflow action;
# it is deliberately not committed to this code repository.
need((ROOT / "docs/K3_USER_EXECUTION.md").is_file(), "archived K3 documentation was not restored")

diff = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    cwd=REPO, capture_output=True, text=True, check=True,
)
changed = set(diff.stdout.splitlines())
# This branch intentionally stacks the separately audited K5 recovery overlay
# and Phase-1 VM runtime regression additions on top of the K3 integration.
stacked_paths = {
    ".github/workflows/euk-u2.yml",
    "ExileKernel/K5_MANIFEST.json",
    "ExileKernel/scripts/audit_k5.py",
    "ExileKernel/scripts/test_k5.py",
    "ExileKernel/scripts/audit_vm_runtime.py",
    "ExileKernel/scripts/test_vm_runtime_backend.py",
    "ExileKernel/src/runtime/mod.rs",
    "ExileKernel/src/runtime/smp_activation.rs",
    "ExileKernel/src/k5/boot_auth.rs",
    "ExileKernel/src/k5/crash_storage.rs",
    "ExileKernel/src/k5/key_policy.rs",
    "ExileKernel/src/k5/mod.rs",
    "ExileKernel/src/k5/recovery_runtime.rs",
    "ExileKernel/src/k5/rollback_guard.rs",
    "ExileKernel/src/k5/update_transaction.rs",
}
expected_scope = expected_new | expected_modified | stacked_paths
need(expected_new | expected_modified <= changed,
     "K3-owned paths are missing from the pull request diff")
need(changed <= expected_scope,
     "unauthorized stacked path(s): " + repr(sorted(changed - expected_scope)))
need(not any(path.startswith("Kernel/") for path in changed), "protected Kernel/ changed")
need(not any(path.startswith("ExileKernel/docs/") for path in changed),
     "documentation must remain in EXILE-OS-DOCUMENTATION")

print("K3 integration facade audit PASS: 12 adapters, opt-in compile gate, exact source scope.")
print("No default-boot activation or ring-3/QEMU/hardware acceptance is claimed.")
