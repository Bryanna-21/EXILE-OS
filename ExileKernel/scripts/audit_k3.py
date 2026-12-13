#!/usr/bin/env python3
"""Fail-closed K3 integration-surface and opt-in build audit; not runtime evidence."""
from pathlib import Path
import ast
import json
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent


def need(ok, message):
    if not ok:
        raise SystemExit("K3 audit FAILED: " + message)


manifest = json.loads((ROOT / "K3_MANIFEST.json").read_text(encoding="utf-8"))
expected_new = {"ExileKernel/scripts/test_k3_ipc_runtime.py"}
expected_modified = {
    "ExileKernel/K3_MANIFEST.json",
    "ExileKernel/scripts/audit_k3.py",
    "ExileKernel/scripts/test_k3.py",
    "ExileKernel/src/k3/ipc_runtime.rs",
    "ExileKernel/scripts/build.py",
}
need(manifest["milestone"] == "K3-USER-EXECUTION", "wrong milestone")
need(manifest["status"] == "ring3-smoke-runtime-candidate", "status must describe QEMU smoke candidate, not full K3 acceptance")
need(manifest["runtime_activation"] == "opt-in ring-3 smoke only; full acceptance remains blocked", "runtime must remain opt-in and incomplete")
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
need("#[cfg(euk_k3_runtime)]" in kernel and "super::k3::runtime::run" in kernel, "K3 runtime handoff must be behind its explicit cfg")
need("--k3" in build and "if a.k3:" in build, "K3 build option or dependency expansion missing")
need("--k3-runtime" in build and "if a.k3_runtime:" in build and "euk_k3_runtime" in build, "K3 runtime build flag/cfg missing")
need("a.high_half = True" in build and "a.u4 = True" in build and "a.u3 = True" in build, "K3 runtime must compose U2/U3/U4 high-half prerequisites")
need("ring3_smoke.S" in build and "ring3_smoke.ld" in build, "static user ELF fixture build missing")
need("pub(crate) use address_space as d5_address_space" in kernel, "D5/G4/U2 address-space types must share one module identity")
need("a.d6 = True" in build and "a.g4 = True" in build and "a.g5 = True" in build,
     "K3 must compile its D5/G4/B3/D6/G5 dependencies together")
need("euk_k3" in build, "K3 cfg not passed to rustc")
need("unsafe { space.activate() }" in (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8"),
     "CR3 activation adapter missing")
need("kernel upper-half" in (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8"),
     "CR3 activation safety precondition missing")
ipc = (ROOT / "src/k3/ipc_runtime.rs").read_text(encoding="utf-8")
need("pub struct K3IpcRuntime" in ipc and "register_process" in ipc and
     "create_pair_handles" in ipc and "send_blocking" in ipc and "recv_blocking" in ipc and
     "destroy_process" in ipc, "process-owned D6 IPC facade is incomplete")
ipc_test = (ROOT / "scripts/test_k3_ipc_runtime.py").read_text(encoding="utf-8")
need("K3 process-owned IPC facade tests" in ipc_test and "no_std metadata compile" in ipc_test,
     "K3 IPC host/no_std test coverage missing")

runtime = (ROOT / "src/k3/runtime.rs").read_text(encoding="utf-8")
need("include_bytes!(\"../../build/k3-ring3-user.elf\")" in runtime, "static user ELF must be embedded into the opt-in kernel build")
need("loader::load" in runtime and "space.activate()" in runtime and "enter_user(&frame)" in runtime, "ring-3 runtime must load ELF, activate CR3 and enter user mode")
need("Sysno::GetPid" in runtime and "Sysno::Yield" in runtime and "SyscallError::NoSys" in runtime and "UNKNOWN_SYSCALL" in runtime and "RETURN_MAGIC" in runtime, "valid/invalid user-origin syscall/SYSRET round-trip check missing")
need("crate::pic::Pic::with_default_base" in runtime and "pic.init()" in runtime and
     "pic.disable_all()" in runtime,
     "legacy PIC must be remapped and every IRQ masked before user RFLAGS enables interrupts")
qemu = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
need("qemu-system-x86_64" in qemu and '"pc", "q35"' in qemu and "returncode != 33" in qemu and "invalid syscall rejected" in qemu, "ring-3 QEMU valid/invalid syscall acceptance runner missing")

for rel in ("scripts/audit_k3.py", "scripts/test_k3.py", "scripts/test_k3_ipc_runtime.py", "scripts/test_k3_ring3_qemu.py"):
    ast.parse((ROOT / rel).read_text(encoding="utf-8"), filename=rel)

# Documentation is restored from EXILE-OS-DOCUMENTATION by the workflow action;
# it is deliberately not committed to this code repository.
need((ROOT / "docs/K3_USER_EXECUTION.md").is_file(), "archived K3 documentation was not restored")

if os.environ.get("GITHUB_ACTIONS") == "true":
    subprocess.run(["git", "fetch", "origin", "main"], cwd=REPO, check=True,
                   capture_output=True, text=True)
main_ref = "FETCH_HEAD" if os.environ.get("GITHUB_ACTIONS") == "true" else "origin/main"
diff = subprocess.run(
    ["git", "diff", "--name-only", f"{main_ref}...HEAD"],
    cwd=REPO, capture_output=True, text=True, check=True,
)
changed = set(diff.stdout.splitlines())
downstream_overlay = os.environ.get("EUK_ALLOW_DOWNSTREAM_OVERLAY") == "1"
if not downstream_overlay and "ExileKernel/K3_MANIFEST.json" in changed:
    need(changed == expected_new | expected_modified,
         "changed-path scope mismatch: " + repr(sorted(changed ^ (expected_new | expected_modified))))
elif not downstream_overlay:
    # K3 is already merged on main. On unrelated downstream PRs, keep every
    # K3 static/runtime contract check but do not demand replay of its delivery diff.
    print("K3 post-merge audit mode: implementation inventory already belongs to the base.")
need(not any(path.startswith("Kernel/") for path in changed), "protected Kernel/ changed")
need(not any(path.startswith("ExileKernel/docs/") for path in changed),
     "documentation must remain in EXILE-OS-DOCUMENTATION")

print("K3 ring-3 smoke audit PASS: static ELF, opt-in high-half U4 handoff, valid/invalid syscall round-trips and exact source scope.")
print("Full multi-process, IPC, fault-containment, reclamation and hardware acceptance remain blocked.")
