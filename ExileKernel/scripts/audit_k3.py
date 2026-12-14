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
if os.environ.get("GITHUB_ACTIONS") == "true":
    subprocess.run(
        ["git", "fetch", "origin", "main"],
        cwd=REPO,
        check=True,
        capture_output=True,
        text=True,
    )
main_ref = "FETCH_HEAD" if os.environ.get("GITHUB_ACTIONS") == "true" else "origin/main"
expected_new = set()
expected_modified = {
    "ExileKernel/K3_MANIFEST.json",
    "ExileKernel/scripts/audit_guardian_a2.py",
    "ExileKernel/scripts/audit_guardian_b.py",
    "ExileKernel/scripts/audit_guardian_c.py",
    "ExileKernel/scripts/audit_guardian_d.py",
    "ExileKernel/scripts/audit_guardian_f6.py",
    "ExileKernel/scripts/audit_j1.py",
    "ExileKernel/scripts/audit_j2.py",
    "ExileKernel/scripts/audit_j3.py",
    "ExileKernel/scripts/audit_k1.py",
    "ExileKernel/scripts/audit_k3.py",
    "ExileKernel/scripts/test_k3_ring3_qemu.py",
    "ExileKernel/src/k3/fixtures/ring3_smoke.S",
    "ExileKernel/src/k3/runtime.rs",
    "ExileKernel/src/kernel.rs",
}
need(manifest["milestone"] == "K3-USER-EXECUTION", "wrong milestone")
need(manifest["status"] == "live-ipc-runtime-candidate", "status must describe the live IPC candidate, not full K3 acceptance")
need(manifest["runtime_activation"] == "opt-in two-process ring-3 D5/D6 capability-transfer and user-fault-containment smoke only; full K3 acceptance remains blocked", "runtime must remain opt-in and incomplete")
baseline = manifest["baseline_commit"]
need(
    isinstance(baseline, str)
    and len(baseline) == 40
    and all(char in "0123456789abcdef" for char in baseline),
    "K3 manifest baseline must be a full commit SHA",
)
baseline_is_ancestor = subprocess.run(
    ["git", "merge-base", "--is-ancestor", baseline, main_ref],
    cwd=REPO,
    capture_output=True,
    text=True,
).returncode == 0
need(baseline_is_ancestor, "K3 manifest baseline must be an ancestor of current main")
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
runtime_compact = "".join(runtime.split())
need("include_bytes!(\"../../build/k3-ring3-user.elf\")" in runtime, "static user ELF must be embedded into the opt-in kernel build")
need("D5 ProcessTable owns two processes and two user threads" in runtime
     and "processes.prepare_launch(" in runtime_compact and "processes.switch_context_for(" in runtime_compact,
     "QEMU runtime must report D5 ProcessTable-backed process identities")
need("impl ProcessEnv for K3ProcessEnv" in runtime and "PROCESS_ENV_PTR" in runtime
     and "runtime_state()" in runtime and "env.active_cr3 = kernel_root" in runtime,
     "live D5 process teardown must use the real H2-backed physical/frame environment and active-CR3 guard")
need("loader::load" in runtime and "ProcessTable::<4>::new()" in runtime
     and "processes.create(" in runtime_compact and "processes.add_thread(" in runtime_compact
     and "processes.prepare_launch(" in runtime_compact and "processes.launch_info(" in runtime_compact
     and "processes.switch_context_for(" in runtime_compact and "processes.exit(" in runtime_compact
     and "processes.thread_exited(" in runtime_compact and "processes.live() != 0" in runtime
     and "scheduler.block_current(" in runtime_compact and "scheduler.switch_complete(" in runtime_compact
     and "enter_user(&frame_b)" in runtime_compact,
     "ring-3 runtime must use D5 ProcessTable ownership, thread records, launch frames and CR3 contexts")
need("AddressSpace::new" in runtime and "ProcessTable" in runtime and "ProcState::Running" in runtime
     and "processes.owner_of(thread_a)" in runtime_compact and "processes.owner_of(thread_b)" in runtime_compact,
     "two live D5 ProcessTable processes and their owned threads must be retained by the runtime")
need("USER_DATA_VA" in runtime and "data_a == data_b" in runtime and "activate_cr3_value" in runtime,
     "same-VA private mapping and syscall-boundary CR3 handoff missing")
need("PROCESS_A_ARG" in runtime and "PROCESS_B_ARG" in runtime and "DATA_PA_A" in runtime and "DATA_PA_B" in runtime
     and "PID_A" in runtime and "PID_B" in runtime,
     "per-process PID and private memory isolation verification missing")
need("Sysno::Write" in runtime and "copy_from_user" in runtime and "SyscallError::Fault" in runtime
     and "ACTIVE_SPACE" in runtime,
     "user-origin write must use the active D5 address space and validate/copy user memory")
need("EUK: K3 dual-process CR3 handoff and isolation ok" in runtime,
     "dual-process runtime acceptance marker missing")
need("Sysno::GetPid" in runtime and "Sysno::Yield" in runtime and "SyscallError::NoSys" in runtime
     and "UNKNOWN_SYSCALL" in runtime and "PROCESS_A_MAGIC" in runtime and "PROCESS_B_MAGIC" in runtime,
     "valid/invalid user-origin syscall/SYSRET checks for both processes are missing")
need("Sysno::IpcSend" in runtime and "Sysno::IpcReceive" in runtime
     and "ipc.send_wire(" in runtime and "ipc.receive_blocking(" in runtime
     and "ipc.receive_resume(" in runtime and "ipc.destroy_process(" in runtime
     and "TransferRequest" in runtime and "with_move" in runtime and "rights_of(" in runtime
     and "close_handle(" in runtime and "copy_to_user(" in runtime
     and "K3 D6 IPC send/block/wake/resume accepted" in runtime,
     "live process-owned D6 IPC syscall send/block/wake/resume path is incomplete")
need("static K3_IPC_STORAGE" in runtime and "static K3_SYNC_STORAGE" in runtime
     and "StaticCell(UnsafeCell::new(K3IpcRuntime::new()))" in runtime,
     "large D6 IPC/SyncDomain tables must remain off the 16 KiB bootstrap stack")
need("crate::k3_handle_user_fault!(frame, cr2);" in kernel
     and "macro_rules! k3_handle_user_fault" in kernel
     and "$crate::k3::runtime::handle_user_fault($frame, $cr2)" in kernel
     and "pub fn handle_user_fault" in runtime
     and "FaultAction::TerminateProcess" in runtime
     and "env.scheduler.wake(env.thread_a)" in runtime
     and "env.frame_a = *frame" in runtime
     and "faulted_handle_b: Option<ProcHandle>" in runtime
     and "env.faulted_handle_b = Some(handle_b)" in runtime
     and "faulted_handle_b.take()" in runtime
     and ".thread_exited(env, faulted_handle_b, thread_b, -1)" in runtime
     and "processes.wait_child(handle_a, faulted_handle_b)" in runtime
     and "K3 process B deferred reap/reclaim completed" in runtime
     and "K3 live IPC request sent with moved capability" in runtime
     and "K3 live IPC request received; transferred rights verified" in runtime,
     "live capability transfer and process-local user-fault recovery integration missing")
usermode = (ROOT / "src/d5/usermode.rs").read_text(encoding="utf-8")
need("IpcSend = 5" in usermode and "IpcReceive = 6" in usermode
     and "Sysno::IpcSend | Sysno::IpcReceive => Err(SyscallError::NoSys)" in usermode,
     "D5 syscall numbers must reserve K3 IPC calls and fail closed outside K3 runtime")
need("crate::pic::Pic::with_default_base" in runtime and "pic.init()" in runtime and
     "pic.disable_all()" in runtime,
     "legacy PIC must be remapped and every IRQ masked before user RFLAGS enables interrupts")
qemu = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
need("qemu-system-x86_64" in qemu and '"pc", "q35"' in qemu and "returncode != 33" in qemu
     and "dual-process CR3 handoff and isolation ok" in qemu
     and "D5 ProcessTable owns two processes and two user threads" in qemu
     and "D5 ProcessTable exit/reap/reclaim ok" in qemu
     and "K3 D6 IPC send/block/wake/resume accepted" in qemu
     and "K3 D6 IPC receiver blocked; scheduler selected process A" in qemu
     and "K3 live IPC request sent with moved capability" in qemu
     and "K3 IPC invalid copy-out pointer rejected" in qemu
     and "K3 live IPC request received; transferred rights verified" in qemu
     and "K3 user fault contained: process B terminated; process A resumed" in qemu
     and "K3 user fault isolated; surviving process A resumed" in qemu
     and "user write syscall accepted: process-A" in qemu
     and "user write syscall accepted: process-B" in qemu,
     "dual-process ring-3 QEMU acceptance runner missing")
fixture = (ROOT / "src/k3/fixtures/ring3_smoke.S").read_text(encoding="utf-8")
need("0x00600000" in fixture and "0x00601000" in fixture and "0x00602000" in fixture
     and "mov rax, 5" in fixture and "mov rax, 6" in fixture and "0xCAFE" in fixture
     and "0x0000800000000000" in fixture and "0x4B335F50524F4341" in fixture
     and "ud2" in fixture and "xor rdi, rdi" in fixture,
     "two-process fixture must block in D6 receive, transfer a capability, fault B and exit A")

for rel in ("scripts/audit_k3.py", "scripts/test_k3.py", "scripts/test_k3_ipc_runtime.py", "scripts/test_k3_ring3_qemu.py"):
    ast.parse((ROOT / rel).read_text(encoding="utf-8"), filename=rel)

# Documentation is restored from EXILE-OS-DOCUMENTATION by the workflow action;
# it is deliberately not committed to this code repository.
need((ROOT / "docs/K3_USER_EXECUTION.md").is_file(), "archived K3 documentation was not restored")

diff = subprocess.run(
    ["git", "diff", "--name-only", f"{main_ref}...HEAD"],
    cwd=REPO, capture_output=True, text=True, check=True,
)
changed = set(diff.stdout.splitlines())
downstream_overlay = os.environ.get("EUK_ALLOW_DOWNSTREAM_OVERLAY") == "1"
if not downstream_overlay and "ExileKernel/K3_MANIFEST.json" in changed:
    need(changed <= (expected_new | expected_modified),
         "changed-path scope mismatch: " + repr(sorted(changed - (expected_new | expected_modified))))
elif not downstream_overlay:
    # K3 is already merged on main. On unrelated downstream PRs, keep every
    # K3 static/runtime contract check but do not demand replay of its delivery diff.
    print("K3 post-merge audit mode: implementation inventory already belongs to the base.")
need(not any(path.startswith("Kernel/") for path in changed), "protected Kernel/ changed")
need(not any(path.startswith("ExileKernel/docs/") for path in changed),
     "documentation must remain in EXILE-OS-DOCUMENTATION")

print("K3 dual ring-3 audit PASS: D5 process isolation, D6 capability transfer, IPC block/wake/resume and process-local fault recovery are wired behind opt-in runtime.")
print("Full K3 acceptance remains blocked by architecture-level context switching, exhaustive fault recovery and K4 hardware/SMP evidence.")
