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
expected_new = set()
expected_modified = {
    ".github/workflows/euk-k3-user-execution.yml",
    "ExileKernel/K3_MANIFEST.json",
    "ExileKernel/scripts/audit_guardian_b.py",
    "ExileKernel/scripts/audit_guardian_c.py",
    "ExileKernel/scripts/audit_guardian_d.py",
    "ExileKernel/scripts/audit_j1.py",
    "ExileKernel/scripts/audit_j2.py",
    "ExileKernel/scripts/audit_j3.py",
    "ExileKernel/scripts/audit_k3.py",
    "ExileKernel/scripts/test_i1_integration.py",
    "ExileKernel/scripts/test_k3_ring3_qemu.py",
    "ExileKernel/src/k3/cr3_switch.rs",
    "ExileKernel/src/k3/fixtures/ring3_smoke.S",
    "ExileKernel/src/k3/runtime.rs",
    "ExileKernel/src/traps.rs",
}
need(manifest["milestone"] == "K3-USER-EXECUTION", "wrong milestone")
need(manifest["status"] == "two-process ring-3 candidate with live IPC capability transfer and user-fault containment; validation pending", "status must describe the opt-in candidate without claiming acceptance")
need(manifest["runtime_activation"] == "opt-in two-address-space ring-3 process/IPC/fault-containment QEMU path only; full K3 acceptance remains blocked", "runtime must remain opt-in and incomplete")
need(set(manifest["runtime_prerequisites"]) == {"K2-MEM", "K2-TRAP", "K2-SCHED"},
     "K2 prerequisite set changed")
need(manifest["new_file_count"] == len(manifest["new_paths"]) == len(expected_new),
     "new-file inventory count mismatch")
need(set(manifest["new_paths"]) == expected_new, "new-file inventory mismatch")
need(set(manifest["modified_paths"]) == expected_modified, "modified-file inventory mismatch")
need(manifest["default_boot_path_changed"] is False, "default boot path must remain unchanged")
need(manifest["kernel_module_graph_changed"] is False, "K3 must not change the existing kernel module graph")

for rel in sorted(expected_new):
    path = REPO / rel
    need(path.is_file() and path.stat().st_size > 80, "missing/trivial " + rel)
    source = path.read_text(encoding="utf-8")
    need("std::" not in source and "alloc::" not in source, "std/alloc leaked into " + rel)

kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
traps = (ROOT / "src/traps.rs").read_text(encoding="utf-8")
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
switch = (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8")
need("kernel upper-half" in switch and "activate_cr3_value" in switch and
     "Cr3SwitchError::InvalidRoot" in switch and "mov cr3" in switch,
     "validated single-CPU CR3 handoff boundary or safety precondition missing")
ipc = (ROOT / "src/k3/ipc_runtime.rs").read_text(encoding="utf-8")
need("pub struct K3IpcRuntime" in ipc and "register_process" in ipc and
     "create_pair_handles" in ipc and "send_blocking" in ipc and "recv_blocking" in ipc and
     "destroy_process" in ipc, "process-owned D6 IPC facade is incomplete")
ipc_test = (ROOT / "scripts/test_k3_ipc_runtime.py").read_text(encoding="utf-8")
need("K3 process-owned IPC facade tests" in ipc_test and "no_std metadata compile" in ipc_test,
     "K3 IPC host/no_std test coverage missing")
need("process_owned_wire_send_blocks_wakes_resumes_and_teardown_revokes_handles" in ipc
     and "check_invariants" in ipc and "receive_blocking" in ipc and "destroy_process" in ipc,
     "K3 process-owned IPC must test transfer, block/wake/resume and teardown")

runtime = (ROOT / "src/k3/runtime.rs").read_text(encoding="utf-8")
need("include_bytes!(\"../../build/k3-ring3-user.elf\")" in runtime, "static user ELF must be embedded into the opt-in kernel build")
need("D5 ProcessTable owns two processes and two user threads" in runtime
     and "processes.prepare_launch(" in runtime and "processes.switch_context_for(" in runtime,
     "QEMU runtime must report D5 ProcessTable-backed process identities")
need("impl ProcessEnv for K3ProcessEnv" in runtime and "PROCESS_ENV_PTR" in runtime
     and "runtime_state()" in runtime and "env.active_cr3 = kernel_root" in runtime,
     "live D5 process teardown must use the real H2-backed physical/frame environment and active-CR3 guard")
need("loader::load" in runtime and "ProcessTable::<4>::new()" in runtime
     and "processes.create(" in runtime and "processes.add_thread(" in runtime
     and "processes.prepare_launch(" in runtime and "processes.launch_info(" in runtime
     and "processes.switch_context_for(" in runtime and "processes.exit(" in runtime
     and "processes.thread_exited(" in runtime and "processes.live() != 0" in runtime
     and "scheduler.block_current(" in runtime and "scheduler.switch_complete(" in runtime
     and "enter_user(&frame_a)" in runtime,
     "ring-3 runtime must use D5 ProcessTable ownership, thread records, launch frames and CR3 contexts")
need("AddressSpace::new" in runtime and "ProcessTable" in runtime and "ProcState::Running" in runtime
     and "processes.owner_of(thread_a)" in runtime and "processes.owner_of(thread_b)" in runtime,
     "two live D5 ProcessTable processes and their owned threads must be retained by the runtime")
need("USER_DATA_VA" in runtime and "data_a == data_b" in runtime and "activate_cr3_value" in runtime,
     "same-VA private mapping and syscall-boundary CR3 handoff missing")
need("PROCESS_A_ARG" in runtime and "PROCESS_B_ARG" in runtime and "DATA_PA_A" in runtime and "DATA_PA_B" in runtime
     and "PID_A" in runtime and "PID_B" in runtime,
     "per-process PID and private memory isolation verification missing")
need("Sysno::Write" in runtime and "copy_from_user" in runtime and "SyscallError::Fault" in runtime
     and "ACTIVE_SPACE" in runtime,
     "user-origin write must use the active D5 address space and validate/copy user memory")
need("handle_user_fault(frame, cr2)" in traps and "classify_user_fault" in runtime
     and "FaultAction::TerminateProcess" in runtime and "scheduler.wake(thread_a)" in runtime
     and "PROCESS_A_RETURN_RIP" in runtime and "thread_exited(env, handle_b" in runtime,
     "ring-3 user-fault containment must terminate/reap B and resume the saved A continuation")
need("K3_SYS_IPC_SEND" in runtime and "K3_SYS_IPC_RECV" in runtime
     and "ipc.send_wire" in runtime and "ipc.receive" in runtime
     and "TransferRequest" in runtime and "with_move" in runtime
     and "ipc.rights_of" in runtime and "ipc.close_handle" in runtime
     and "copy_to_user" in runtime,
     "live ring-3 IPC request/receive and capability transfer boundary missing")
need("SyncDomain<4, 96>" in runtime and "ipc.destroy_process" in runtime
     and "ipc.check_invariants()" in runtime,
     "live D6 IPC lifecycle and process teardown integration missing")
need("EUK: K3 dual-process CR3 handoff and isolation ok" in runtime,
     "dual-process runtime acceptance marker missing")
need("Sysno::GetPid" in runtime and "Sysno::Yield" in runtime and "SyscallError::NoSys" in runtime
     and "UNKNOWN_SYSCALL" in runtime and "PROCESS_A_MAGIC" in runtime and "PROCESS_B_MAGIC" in runtime,
     "valid/invalid user-origin syscall/SYSRET checks for both processes are missing")
need("crate::pic::Pic::with_default_base" in runtime and "pic.init()" in runtime and
     "pic.disable_all()" in runtime,
     "legacy PIC must be remapped and every IRQ masked before user RFLAGS enables interrupts")
qemu = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
need("qemu-system-x86_64" in qemu and '"pc", "q35"' in qemu and "returncode != 33" in qemu
     and "dual-process CR3 handoff and isolation ok" in qemu
     and "D5 ProcessTable owns two processes and two user threads" in qemu
     and "D5 ProcessTable exit/reap/reclaim ok" in qemu
     and "user write syscall accepted: process-A" in qemu
     and "user write syscall accepted: process-B" in qemu
     and "live IPC request sent with moved capability" in qemu
     and "live IPC request received; transferred rights verified" in qemu
     and "IPC invalid copy-out pointer rejected" in qemu
     and "user fault contained: process B terminated; process A resumed" in qemu
     and "user fault isolated; surviving process A resumed" in qemu,
     "dual-process ring-3 QEMU acceptance runner missing")
fixture = (ROOT / "src/k3/fixtures/ring3_smoke.S").read_text(encoding="utf-8")
need("0x00600000" in fixture and "0x00601000" in fixture
     and "0x0000800000000000" in fixture
     and "cmp rdi, 0xA" in fixture and "cmp rdi, 0xB" in fixture
     and "mov rax, 5" in fixture and "mov rax, 6" in fixture
     and "mov rdi, 0x00601000" in fixture and "ud2" in fixture,
     "two-process fixture must use distinct process arguments, shared private VA, IPC syscalls and controlled user fault")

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

print("K3 dual ring-3 audit PASS: two D5 roots, same-VA private mappings, syscall-boundary CR3 handoff and exact source scope.")
print("Live IPC transfer and process-B #UD containment are opt-in QEMU candidates; blocking/wake, kernel-stack switching, exhaustive fault recovery and SMP acceptance remain blocked.")
