#!/usr/bin/env python3
"""Fail-closed K3 integration-surface and opt-in build audit; not runtime evidence."""
from pathlib import Path
import ast
import json
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]


def need(ok, message):
    if not ok:
        raise SystemExit("K3 audit FAILED: " + message)


def pr_base_sha():
    """Use the immutable PR event base even if main advances before a queued job starts."""
    event_path = os.environ.get("GITHUB_EVENT_PATH")
    if event_path:
        try:
            event = json.loads(Path(event_path).read_text(encoding="utf-8"))
            base = event.get("pull_request", {}).get("base", {}).get("sha")
            if isinstance(base, str) and base:
                return base
        except (OSError, json.JSONDecodeError):
            pass
    return subprocess.check_output(
        ["git", "merge-base", "HEAD", "origin/main"], cwd=REPO, text=True
    ).strip()


manifest = json.loads((ROOT / "K3_MANIFEST.json").read_text(encoding="utf-8"))
expected_new = set()
expected_modified = {
    "Nebula-Kernel/Source/EUK/K2_MEMORY_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/K2_RUNTIME_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/K3_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/K4_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/scripts/audit_k3.py",
    "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py",
    "Nebula-Kernel/Source/EUK/scripts/test_k3_ipc_runtime.py",
    "Nebula-Kernel/Source/EUK/src/d5/process.rs",
    "Nebula-Kernel/Source/EUK/src/k4/cross_cpu_teardown.rs",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_k4.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_k2_memory.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
    "Nebula-Kernel/Source/EUK/src/smp/local_apic.rs",
    "Nebula-Kernel/Source/EUK/src/smp/startup.rs",
    "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
    "Nebula-Kernel/Source/EUK/src/u2/kernel_template.rs",
    "Nebula-Kernel/Source/EUK/src/u2/mapping_apply.rs",
    "Nebula-Kernel/Source/EUK/src/u2/verification.rs",
    ".github/workflows/euk-k3-user-execution.yml",
}
need(manifest["milestone"] == "K3-USER-EXECUTION", "wrong milestone")
need(manifest["status"] == "architecture-context-switch-runtime-candidate", "status must describe the dispatcher-backed architecture context-switch candidate, not full K3 acceptance")
need(manifest["runtime_activation"] == "opt-in two-process ring-3 D5/D6 capability-transfer, PIT-timed IPC, live CANCEL-right transfer/cancellation, capability-handle revocation and user-fault-containment with per-thread kernel-stack context switching; full K3 acceptance remains blocked", "runtime must remain opt-in and incomplete")
downstream_overlay = (
    os.environ.get("EUK_ALLOW_DOWNSTREAM_OVERLAY") == "1"
    or os.environ.get("GITHUB_HEAD_REF") == "euk/k2-runtime-acceptance-completion"
    or os.environ.get("GITHUB_HEAD_REF") == "euk/k5-security-recovery-release"
    or os.environ.get("GITHUB_HEAD_REF") == "repair/k5-ci-postmerge-2026-12-15"
    or os.environ.get("GITHUB_HEAD_REF") == "euk/k-service-userspace-services"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-final-build-completion-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-k3-process-runtime-completion"
    or os.environ.get("GITHUB_REF_NAME") == "delivery/euk-final-build-completion-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-k3-current-main-validation-2026-12-17"
    or os.environ.get("GITHUB_REF_NAME") == "delivery/euk-k3-current-main-validation-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-k4-current-main-scheduler-integration-2026-12-17"
    or os.environ.get("GITHUB_REF_NAME") == "delivery/euk-k4-current-main-scheduler-integration-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") in ("nebula/final-kernel-consolidation-2026-12-20", "nebula/final-acceptance-retirement-2026-12-20", "nebula/per-cpu-runtime-2026-12-21")
    or os.environ.get("GITHUB_REF_NAME") in ("nebula/final-kernel-consolidation-2026-12-20", "nebula/final-acceptance-retirement-2026-12-20", "nebula/per-cpu-runtime-2026-12-21")
)
main_baseline = pr_base_sha()
if not downstream_overlay:
    # K3's exact delivery baseline is checked only when this PR changes the K3
    # manifest. Unrelated milestone PRs still run the K3 regression audit, but
    # must not be forced to rewrite an already-merged K3 baseline to their PR base.
    baseline_changed = subprocess.check_output(
        ["git", "diff", "--name-only", f"{main_baseline}...HEAD"],
        cwd=REPO, text=True,
    ).splitlines()
    if "Nebula-Kernel/Source/EUK/K3_MANIFEST.json" in baseline_changed:
        need(manifest["baseline_commit"] == main_baseline,
             "K3 delivery baseline must match the immutable PR event base")
    else:
        baseline_ancestor = subprocess.run(
            ["git", "merge-base", "--is-ancestor", manifest["baseline_commit"], main_baseline],
            cwd=REPO, check=False,
        )
        need(baseline_ancestor.returncode == 0,
             "merged K3 predecessor baseline must remain an ancestor of the immutable PR base")
else:
    baseline_ancestor = subprocess.run(
        ["git", "merge-base", "--is-ancestor", manifest["baseline_commit"], "HEAD"],
        cwd=REPO, check=False,
    )
    need(baseline_ancestor.returncode == 0,
         "K3 predecessor baseline must remain an ancestor of the downstream candidate")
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
need("a.irq = True" in build and "euk_irq" in build, "K3 runtime must enable the existing C3 PIC/IRQ path")
need("if a.high_half and (a.uefi or (a.smp and not (a.k3_runtime and a.k4_smp)) or a.vm_selftest_fault or a.fault or a.demo or a.traps or (a.irq and not a.k3_runtime)):" in build, "K3 SMP must require the K4 reclamation integration")
need("ring3_smoke.S" in build and "ring3_smoke.ld" in build, "static user ELF fixture build missing")
need("pub(crate) use address_space as d5_address_space" in kernel, "D5/G4/U2 address-space types must share one module identity")
need("a.d6 = True" in build and "a.g4 = True" in build and "a.g5 = True" in build,
     "K3 must compile its D5/G4/B3/D6/G5 dependencies together")
need("euk_k3" in build, "K3 cfg not passed to rustc")
need("unsafe { space.activate() }" in (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8"),
     "CR3 activation adapter missing")
cpu_local = (ROOT / "src/smp/cpu_local.rs").read_text(encoding="utf-8")
need("pub active_cr3: AtomicU64" in cpu_local and "pub fn active_cr3(&self)" in cpu_local
     and "pub fn set_active_cr3(&self, cr3: u64)" in cpu_local,
     "per-CPU active address-space residency tracking missing")
cr3_switch = (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8")
need("#[cfg(euk_k4_smp)]" in cr3_switch and "current().set_active_cr3(cr3)" in cr3_switch
     and "lock_address_space_transitions()" in cr3_switch
     and "Cr3SwitchError::TransitionBusy" in cr3_switch,
     "K3 CR3 activation must serialize and publish the incoming root to the K4 per-CPU ledger")
cross_cpu = (ROOT / "src/k4/cross_cpu_teardown.rs").read_text(encoding="utf-8")
need("active_cpu_mask" in cross_cpu and "invalidate_before_reclaim" in cross_cpu
     and "crate::smp::shootdown::shootdown" in cross_cpu
     and "ShootdownFailure::Timeout" in cross_cpu
     and "ReclaimGateError::HardwareUnavailable" in cross_cpu
     and "ADDRESS_SPACE_TRANSITION_LOCK" in cross_cpu
     and "lock_address_space_transitions" in cross_cpu
     and "preempt::disable" in cross_cpu
     and "SHOOTDOWN_SPIN_LIMIT" in cross_cpu
     and "SHOOTDOWN.service(&mut local_flush)" in cross_cpu
     and "HwFlush" in cross_cpu,
     "K3 SMP reclamation must serialize CR3 activation, require per-CPU inactivity and acknowledged remote shootdown")
process = (ROOT / "src/d5/process.rs").read_text(encoding="utf-8")
need("fn address_space_active(&self, cr3: u64) -> bool" in process
     and "fn invalidate_address_space(&mut self, _cr3: u64)" in process
     and "self.address_space_active(cr3)" in process
     and "self.invalidate_address_space(cr3).map_err(Error::Env)?" in process
     and "TlbUncertain" in process
     and "remote_cpu_residency_prevents_process_space_reclamation" in process
     and "remote_tlb_timeout_keeps_process_frames_owned_until_retry_acknowledges" in process,
     "D5 destruction must fail closed until every CPU is inactive and remote TLB invalidation succeeds")
ipc_runner = (ROOT / "scripts/test_k3_ipc_runtime.py").read_text(encoding="utf-8")
need("process::tests::concurrent_multi_process_exit_reap_cycles_preserve_accounting:" in ipc_runner
     and "process::tests::remote_cpu_residency_prevents_process_space_reclamation:" in ipc_runner
     and "process::tests::remote_tlb_timeout_keeps_process_frames_owned_until_retry_acknowledges:" in ipc_runner,
     "K3 host runner must require concurrent process stress and both remote-reclamation failure tests")
need("fn concurrent_multi_process_exit_reap_cycles_preserve_accounting()" in process,
     "D5 must exercise concurrent multi-process exit/reap accounting under repeated resource reuse")
k3_runtime_source = (ROOT / "src/k3/runtime.rs").read_text(encoding="utf-8")
need("fn address_space_active(&self, cr3: u64)" in k3_runtime_source
     and "cross_cpu_teardown::active_on_any_cpu(cr3)" in k3_runtime_source
     and "cross_cpu_teardown::invalidate_before_reclaim(cr3)" in k3_runtime_source
     and "Err(EnvError::TlbUncertain)" in k3_runtime_source,
     "K3 ProcessEnv must connect D5 reclamation to K4 active-CR3 and shootdown owners")
need('"--k3-runtime", "--k4", "--smp"' in (ROOT / "scripts/test_k3.py").read_text(encoding="utf-8"),
     "K3/K4 SMP combined no_std build coverage missing")
pipeline = (REPO / ".github/workflows/pipeline.yml").read_text(encoding="utf-8")
euk_action = (REPO / ".github/actions/euk/action.yml").read_text(encoding="utf-8")
test_action = (REPO / ".github/actions/test/action.yml").read_text(encoding="utf-8")
need("uses: ./.github/actions/euk" in pipeline and "uses: ./.github/actions/test" in pipeline,
     "staged pipeline must wire EUK host validation and runtime acceptance")
need("nasm" in euk_action.lower() and "test_k3.py" in euk_action
     and "test_k3_ipc_runtime.py" in (ROOT / "scripts/test_k3.py").read_text(encoding="utf-8"),
     "EUK stage must install NASM and run K3 host/IPC regression suites")
need("test_k3_ring3_qemu.py" in test_action,
     "runtime stage must retain the K3/K4 pc/q35 QEMU regression")
k3_qemu = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
need('"--k3-runtime", "--k4", "--smp"' in k3_qemu
     and '"-smp", str(vcpus)' in k3_qemu
     and 'for machine in ("pc", "q35")' in k3_qemu
     and "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim" in k3_qemu
     and "acknowledgements_before_b < 2" in k3_qemu
     and "result.stdout[:process_b_index].count(ack)" in k3_qemu
     and "process_b_index = result.stdout.index(process_b_reclaim)" in k3_qemu,
     "K3 pc/q35 runtime must require two-vCPU K4 remote-shootdown acknowledgements before process-B reclaim")
k4_scheduler = (ROOT / "src/k4/per_cpu_scheduler.rs").read_text(encoding="utf-8")
need("Migration is deliberately limited to Ready threads that have never run." in k4_scheduler
     and "AP process scheduling" in k4_scheduler
     and "A started thread" in k4_scheduler,
     "K3 must preserve the boundary: K4 only migrates never-run kernel threads, not AP user processes or live threads")
switch = (ROOT / "src/k3/cr3_switch.rs").read_text(encoding="utf-8")
need("kernel upper-half" in switch and "activate_cr3_value" in switch and
     "Cr3SwitchError::InvalidRoot" in switch and "mov cr3" in switch,
     "validated single-CPU CR3 handoff boundary or safety precondition missing")
ipc = (ROOT / "src/k3/ipc_runtime.rs").read_text(encoding="utf-8")
need("pub struct K3IpcRuntime" in ipc and "register_process" in ipc and
     "create_pair_handles" in ipc and "send_blocking" in ipc and "recv_blocking" in ipc and
     "destroy_process" in ipc and "pub fn cancel_endpoint" in ipc and "pub fn expire_timeouts" in ipc,
     "process-owned D6 IPC facade is incomplete")
ipc_test = (ROOT / "scripts/test_k3_ipc_runtime.py").read_text(encoding="utf-8")
need("K3 process-owned IPC facade tests" in ipc_test and "no_std metadata compile" in ipc_test
     and "process_owned_cancel_capability_can_be_transferred_to_peer" in ipc,
     "K3 IPC host/no_std test coverage missing")
need("process_owned_wire_send_blocks_wakes_resumes_and_teardown_revokes_handles" in ipc
     and "process_owned_cancel_requires_cancel_right_and_wakes_receiver" in ipc
     and "process_owned_ipc_timeout_expires_once_and_releases_wait" in ipc
     and "process_owned_ipc_negative_rights_matrix_rejects_each_operation" in ipc
     and "process_owned_ipc_repeated_teardown_reclaims_all_handles" in ipc
     and "process_owned_close_handle_revokes_only_the_closed_capability" in ipc
     and "runtime.close_handle" in "".join(ipc.split())
     and "check_invariants" in ipc and "receive_blocking" in ipc and "destroy_process" in ipc,
     "K3 process-owned IPC must test transfer, block/wake/resume, cancellation, timeout and teardown")

j3_audit = (ROOT / "scripts/audit_j3.py").read_text(encoding="utf-8")
need('"Nebula-Kernel/Source/EUK/src/d5/process.rs"' in j3_audit,
     "J3 downstream path guard must explicitly permit the D5 owner extension")
process_owner = (ROOT / "src/d5/process.rs").read_text(encoding="utf-8")
need("pub fn add_thread_on(" in process_owner
     and "pub fn owner_of_on(" in process_owner
     and "pub fn live_owner_identity_on(" in process_owner
     and "pub fn launch_info_on(" in process_owner
     and "pub fn thread_exited_on" in process_owner
     and "record.cpu == cpu && record.handle == t" in process_owner
     and "identical_local_handles_are_distinct_across_cpu_owners" in process_owner
     and "fn current_cpu(&self) -> u32" in process_owner
     and "fn kill_thread_on(" in process_owner
     and "fn reap_thread_on(" in process_owner,
     "D5 must distinguish colliding scheduler-local Handles by CPU and reap/kill on the owning dispatcher")
need("pub fn space_mut(&mut self, h: ProcHandle)" in process_owner,
     "D5 must expose exclusive mutable address-space access for architecture pointer publication")
runtime = (ROOT / "src/k3/runtime.rs").read_text(encoding="utf-8")
kernel_boot = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
need("#[cfg(euk_k3_runtime)]" in kernel_boot
     and "#[cfg(not(euk_k3_runtime))]" in kernel_boot
     and "cfg!(euk_k3_runtime)" not in kernel_boot
     and "K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch" in kernel_boot,
     "K3 high-half ACPI skip must be compile-time gated to preserve the default image")
need("processes.space_mut(handle_a)" in runtime and "processes.space_mut(handle_b)" in runtime,
     "K3 must publish address-space pointers only from exclusive D5 borrows")
need("fn sync_counts(&self)" in runtime and "self.scheduler.with(|_|" in runtime,
     "K3 D6 sync invariants must be read under scheduler serialization")
runtime_compact = "".join(runtime.split())
need("include_bytes!(\"../../build/k3-ring3-user.elf\")" in runtime, "static user ELF must be embedded into the opt-in kernel build")
k3_runtime_contract_checks = {
    "D5 ownership authority": "D5 remains the sole process identity/ownership authority" in runtime,
    "CPU-qualified launch preparation": "processes.prepare_launch_on(" in runtime_compact,
    "per-CPU dispatcher cluster": "staticK3_CLUSTER:Cluster<4,K3StackMem" in runtime_compact,
    "CPU dispatcher installation": "K3_CLUSTER.install(cpu,kernel)" in runtime_compact,
    "CPU-qualified thread creation": "create_in_space_on(" in runtime,
    "CPU-qualified thread exit": "thread_exited_on(env,cpuasu32" in runtime_compact,
}
need(all(k3_runtime_contract_checks.values()),
     "QEMU runtime must register CPU-qualified D5 processes with per-CPU dispatcher slots; "
     "missing: " + ", ".join(name for name, ok in k3_runtime_contract_checks.items() if not ok)
     + "; source=" + str(ROOT / "src/k3/runtime.rs"))
cpu_local = (ROOT / "src/smp/cpu_local.rs").read_text(encoding="utf-8")
usermode = (ROOT / "src/d5/usermode.rs").read_text(encoding="utf-8")
need("pub active_space: AtomicUsize" in cpu_local
     and "pub active_process: AtomicU8" in cpu_local
     and "pub active_pid: AtomicU64" in cpu_local
     and "set_active_process(&self, process: u8, pid: u64)" in cpu_local
     and "need_resched: AtomicBool" in cpu_local,
     "active process identity and address-space pointers must be CPU-local")
need("local.set_active_space(space as usize)" in runtime
     and "local.set_active_process(active, pid)" in runtime
     and ".need_resched" in runtime
     and ".store(true, Ordering::Release)" in runtime
     and ".swap(false, Ordering::AcqRel)" in runtime
     and "K3_RESCHED" not in runtime
     and "current().active_process()" in runtime
     and "ACTIVE_SPACE" not in runtime and "ACTIVE_PROCESS" not in runtime
     and "K3_ACTIVE_CR3" not in runtime,
     "K3 active process, address-space and CR3 state must not be shared globals")

need("pub fn set_current_kernel_stack(top: u64)" in cpu_local
     and "pub(super) fn set_kernel_stack(id: CpuId, top: u64)" in cpu_local
     and "pub syscall_user_rsp: AtomicU64" in cpu_local,
     "per-CPU syscall stack, TSS.RSP0 and user-RSP scratch ownership must be integrated with CpuLocal")
need("SYSCALL_KERNEL_RSP_OFFSET" in usermode
     and "SYSCALL_USER_RSP_OFFSET" in usermode
     and "SYSCALL_KERNEL_RSP_OFFSET" in cpu_local
     and "SYSCALL_USER_RSP_OFFSET" in cpu_local,
     "SYSCALL entry GS offsets must derive from the CpuLocal layout")

qemu_test = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
ap_idle = runtime.split('extern "sysv64" fn k3_ap_idle_entry', 1)[1].split("/// AP bootstrap", 1)[0]
need('asm!("cli"' in ap_idle
     and "local.need_resched.load(Ordering::Acquire)" in ap_idle
     and 'asm!("sti", "hlt"' in ap_idle,
     "K3 AP idle must close the reschedule-IPI check-to-HLT lost-wakeup window")
ap_bootstrap = runtime.split("pub fn ap_enter(cpu: u32) -> !", 1)[1].split("extern \"sysv64\" fn k3_idle", 1)[0]
need('asm!("sti"' in ap_bootstrap and 'asm!("cli"' in ap_bootstrap,
     "K3 AP bootstrap must keep IPIs enabled while waiting and mask IF for initial dispatch")

need("K3_AP_SCHEDULERS_ONLINE.fetch_add(1, Ordering::AcqRel)" in runtime
     and "online_mask() & !1u64" in runtime
     and "K3_AP_SCHEDULERS_ONLINE.load(Ordering::Acquire) < expected_ap_schedulers" in runtime
     and "EUK: K3 AP schedulers online" in runtime
     and "ap_entries != 1" in qemu_test
     and "EUK: K3 AP ring-3 process and syscall path verified" in qemu_test
     and "ap_ring3 != 1" in qemu_test
     and "program_syscall(&mut msr, syscall_entry_address(), percpu)" in runtime
     and "K3_AP_USER_WRITE_SEEN" in runtime
     and "3 => match frame.rax" in runtime
     and "user_write(frame, MSG_C, false)" in runtime,
     "the BSP must verify every AP dispatcher and a real AP ring-3 GetPid/Write/Exit syscall sequence")

need("pub fn ap_enter(cpu: u32) -> !" in runtime
     and "k3_ap_idle_entry" in runtime
     and "K3_CLUSTER_READY.store(true, Ordering::Release)" in runtime
     and "IpiKind::Reschedule" in runtime
     and "crate::smp::ipi::send(" in runtime
     and "K3_KERNEL" not in runtime,
     "K3 APs must enter CPU-local dispatchers and retain separate kernel-only idle contexts")
need("let cpu = crate::smp::cpu_local::current_id() as usize" in runtime
     and "[Option<(crate::thread::Handle, ProcHandle, i32)>; crate::smp::MAX_CPUS]" in runtime
     and "(*K3_EXIT_PENDING.0.get())[cpu]" in runtime,
     "deferred exit/reap continuations must be CPU-local because local Handles can collide")
syscall_body = runtime.split("fn syscall_handler(frame: &mut TrapFrame)", 1)[1].split("fn handle_user_fault", 1)[0]
process_entry_body = runtime.split('extern "sysv64" fn k3_process_entry', 1)[1].split("extern \"sysv64\" fn k3_idle", 1)[0]
idle_body = runtime.split('extern "sysv64" fn k3_idle', 1)[1].split("fn k3_timer_irq", 1)[0]
timer_body = runtime.split("fn k3_timer_irq", 1)[1].split("fn ", 1)[0]
need("fn k3_require_bsp()" in runtime
     and "fn syscall_handler(frame: &mut TrapFrame)" in runtime
     and "fn handle_user_fault(frame: &mut TrapFrame, cr2: u64)" in runtime
     and 'extern "sysv64" fn k3_process_entry(_selector: u64) -> i32' in runtime
     and "let cpu = crate::smp::cpu_local::current_id();" in syscall_body
     and "let cpu = crate::smp::cpu_local::current_id();" in process_entry_body
     and "k3_require_bsp();" not in syscall_body
     and "k3_require_bsp();" not in process_entry_body
     and "k3_require_bsp();" in idle_body
     and "k3_require_bsp();" in timer_body,
     "D5 process entry and syscalls must be CPU-qualified while the BSP-only timer/idle paths remain guarded")
need("crate::k3::runtime::ap_enter(cpu)" in kernel,
     "the SMP AP bootstrap must hand K3 profiles into their per-CPU dispatcher")

need("fn ensure_bsp_cpu_local()" in runtime
     and "cpu_local::init_slot(0, 0, stack_top)" in runtime
     and "cpu_local::install_gs(0)" in runtime,
     "standalone K3 boot must establish the BSP CpuLocal/GS contract before syscall entry")
need("impl ProcessEnv for K3ProcessEnv" in runtime and "PROCESS_ENV_PTR" in runtime
     and "unsafe fn runtime_state<'a>(" in runtime and "K3RuntimeGuard" in runtime
     and "K3_RUNTIME_LOCK: TicketLock<()>" in runtime and "drop(state_guard)" in runtime
     and "runtime_state(&state_guard)" in runtime
     and "local.set_active_cr3(cr3)" in runtime
     and "KThreadError::Thread(ThreadError::StillOnCpu)" in runtime,
     "live D5 teardown must use the H2-backed environment and refuse stack/address-space reclaim before switch completion")
timer_handler = runtime.split("fn k3_timer_irq", 1)[1].split("fn install_k3_timer", 1)[0]
need("let state_guard = K3_RUNTIME_LOCK.lock()" in timer_handler
     and "drop(state_guard)" in timer_handler,
     "K3 timer-side D6 IPC/synchronization access must share the runtime ticket")

k3_process_table_checks = {
    "static ELF loader": "loader::load" in runtime,
    "D5 process table": "ProcessTable::<4>::new()" in runtime,
    "process creation": "processes.create(" in runtime_compact,
    "CPU-qualified thread creation": "processes.add_thread_on(" in runtime_compact,
    "CPU-qualified launch preparation": "processes.prepare_launch_on(" in runtime_compact,
    "CPU-qualified launch info": "processes.launch_info_on(" in runtime_compact,
    "process exit": "processes.exit(" in runtime_compact,
    "CPU-qualified thread exit": "processes.thread_exited_on(" in runtime_compact,
    "live-process zero check": "K3_LIVE_PROCESSES.load(Ordering::Acquire) == 0" in runtime,
    "live-process decrement": "K3_LIVE_PROCESSES.fetch_sub(1, Ordering::AcqRel)" in runtime,
    "two-process publication": "K3_LIVE_PROCESSES.store(2, Ordering::Release)" in runtime,
    "CPU-qualified block": "dispatch::block_current(k3_local_slot()" in runtime_compact,
    "CPU-qualified reschedule": "dispatch::reschedule(k3_local_slot())" in runtime_compact,
    "CPU-qualified exit dispatch": "dispatch::exit_current(k3_local_slot()" in runtime_compact,
    "ring-3 entry": "enter_user(&frame)" in runtime_compact,
    "runtime teardown": "release_runtime_state(processes,env)" in runtime_compact,
}
need(all(k3_process_table_checks.values()),
     "ring-3 runtime must use CPU-qualified D5 ProcessTable ownership, launch frames and CR3 contexts; "
     "missing: " + ", ".join(name for name, ok in k3_process_table_checks.items() if not ok)
     + "; source=" + str(ROOT / "src/k3/runtime.rs"))
need("AddressSpace::new" in runtime and "ProcessTable" in runtime and "ProcState::Running" in runtime
     and "processes.owner_of_on(0,thread_a)" in runtime_compact and "processes.owner_of_on(0,thread_b)" in runtime_compact,
     "two live D5 ProcessTable processes and their owned threads must be retained by the runtime")
need("USER_DATA_VA" in runtime and "data_a == data_b" in runtime and "activate_cr3_value" in runtime,
     "same-VA private mapping and syscall-boundary CR3 handoff missing")
need("PROCESS_A_ARG" in runtime and "PROCESS_B_ARG" in runtime and "DATA_PA_A" in runtime and "DATA_PA_B" in runtime
     and "PID_A" in runtime and "PID_B" in runtime,
     "per-process PID and private memory isolation verification missing")
need("Sysno::Write" in runtime and "copy_from_user" in runtime and "SyscallError::Fault" in runtime
     and "current().active_space() as *mut AddressSpace" in runtime,
     "user-origin write must use the active D5 address space and validate/copy user memory")
need("EUK: K3 dual-process CR3 handoff and isolation ok" in runtime,
     "dual-process runtime acceptance marker missing")
need("K3 per-process kernel stacks distinct and switched ok" in runtime
     and "K3_STACK_TOP_A" in runtime and "K3_STACK_TOP_B" in runtime
     and "K3_STACK_SWITCHES" in runtime and "K3StackMem" in runtime
     and "K3_CLUSTER.install(cpu, kernel)" in runtime
     and "k3_local_slot().with(|kernel| kernel.complete_switch_prev())" in runtime
     and "switch_thread: k3_switch_thread" in runtime
     and "switch_complete: k3_switch_complete" in runtime
     and "cpu_local::set_current_kernel_stack(stack_top)" in runtime
     and "cpu_local::current().kernel_stack_top()" in runtime
     and "cpu_local::current() as *const _ as u64" in runtime
     and "kernel.destroy(thread)" in runtime
     and "K3_CR3_A.store(launch_a.cr3" in runtime
     and "K3_CR3_B.store(launch_b.cr3" in runtime
     and "K3_SPACE_A.store(space_a_ptr" in runtime
     and "K3_SPACE_B.store(space_b_ptr" in runtime
     and "fn create_in_space(" in runtime
     and "kernel.address_space_of(thread_a)" in runtime
     and "kernel.address_space_of(thread_b)" in runtime
     and "K3 canonical scheduler address-space ownership mismatch" in runtime
     and "K3_ADDRESS_SPACE_A" in runtime and "K3_ADDRESS_SPACE_B" in runtime
     and "address_space: crate::thread::AddressSpaceId" in runtime
     and "K3 dispatcher received an unregistered D5 address-space identity" in runtime
     and "K3 canonical address-space identities registered" in runtime,
     "K3 architecture switch must own distinct stacks, update TSS/SYSCALL state and reclaim only after switch completion")
need("Sysno::GetPid" in runtime and "Sysno::Yield" in runtime and "SyscallError::NoSys" in runtime
     and "UNKNOWN_SYSCALL" in runtime and "n if n == UNKNOWN_SYSCALL" in runtime
     and "frame.rax = SyscallError::NoSys as i64 as u64;" in runtime
     and "PROCESS_A_MAGIC" in runtime and "PROCESS_B_MAGIC" in runtime,
     "valid/invalid user-origin syscall/SYSRET checks for both processes are missing")
need("Sysno::IpcSend" in runtime and "Sysno::IpcReceive" in runtime
     and "Sysno::IpcReceiveTimed" in runtime and "Sysno::SleepTicks" in runtime
     and "Sysno::IpcSendGrant" in runtime and "Sysno::IpcReceiveGrant" in runtime
     and "Sysno::IpcCancel" in runtime and "ipc.cancel_endpoint(" in runtime
     and "IpcError::Cancelled" in runtime and "Rights::CANCEL" in runtime
     and "let (_, env) = unsafe { runtime_state(&state_guard) };" in runtime
     and "SyscallError::TimedOut" in runtime
     and "ipc.send_wire(" in runtime and "ipc.receive_blocking(" in runtime
     and "ipc.receive_resume(" in runtime and "ipc.destroy_process(" in runtime
     and "TransferRequest" in runtime and "with_move" in runtime and "rights_of(" in runtime
     and "close_handle(" in runtime and "copy_to_user(" in runtime
     and "K3 D6 IPC send/block/wake/resume accepted" in runtime,
     "live process-owned D6 IPC syscall send/block/wake/resume path is incomplete")
need("rights: Rights::RECV" in runtime and "Err(IpcError::RightsDenied)" in runtime
     and "K3 denied IPC send with receive-only capability" in runtime
     and "Sysno::IpcSendHandle" in runtime
     and "K3 unauthorized IPC CANCEL denied by capability rights" in runtime
     and "K3 live IPC cancellation woke blocked receiver" in runtime
     and "process B transferred CANCEL capability to process A" in runtime
     and "IPC CANCEL capability received by process A" in runtime
     and "duplicate_handle(pid_a, ipc_handle_a, Rights::RECV)" in runtime
     and "USER_DATA_VA + 8" in runtime
     and "K3 unauthorized IPC SEND denied by capability rights" in runtime,
     "live K3 IPC must reject send through a receive-only transferred capability")
need("static K3_IPC_STORAGE" in runtime and "static K3_SYNC_STORAGE" in runtime
     and "StaticCell(UnsafeCell::new(K3IpcRuntime::new()))" in runtime,
     "large D6 IPC/SyncDomain tables must remain off the 16 KiB bootstrap stack")
need("crate::k3_handle_user_fault!(frame);" in kernel
     and "macro_rules! k3_handle_user_fault" in kernel
     and "let __euk_cr2 = if $frame.vector == 14" in kernel
     and "$crate::k3::runtime::handle_user_fault($frame, __euk_cr2)" in kernel
     and kernel.index("crate::k3_handle_user_fault!(frame);") < kernel.index("if !traps::enter_trap()")
     and "pub fn handle_user_fault" in runtime
     and "FaultAction::TerminateProcess" in runtime
     and "env.scheduler.wake(env.thread_a)" in runtime
     and "faulted_handle_b: Option<ProcHandle>" in runtime
     and "env.faulted_handle_b = Some(handle_b)" in runtime
     and "env.faulted_handle_b.take()" in runtime
     and "processes.wait_child(handle_a, handle_b)" in runtime
     and "K3_EXIT_PENDING" in runtime
     and "k3_switch_complete" in runtime
     and "K3 process B deferred reap/reclaim completed" in runtime
     and "K3 live IPC request sent with moved capability" in runtime
     and "K3 live IPC request received; transferred rights verified" in runtime
     and "K3 denied IPC send with receive-only capability" in runtime,
     "live capability transfer and process-local user-fault recovery integration missing")
usermode = (ROOT / "src/d5/usermode.rs").read_text(encoding="utf-8")
need("IpcSend = 5" in usermode and "IpcReceive = 6" in usermode
     and "IpcSendHandle = 7" in usermode and "7 => Self::IpcSendHandle" in usermode
     and "IpcReceiveTimed = 8" in usermode and "8 => Self::IpcReceiveTimed" in usermode
     and "IpcSendGrant = 9" in usermode and "9 => Self::IpcSendGrant" in usermode
     and "IpcReceiveGrant = 10" in usermode and "10 => Self::IpcReceiveGrant" in usermode
     and "IpcCancel = 11" in usermode and "11 => Self::IpcCancel" in usermode
     and "IpcClose = 12" in usermode and "12 => Self::IpcClose" in usermode
     and "BadF = -9" in usermode
     and "TimedOut = -110" in usermode and "Cancelled = -125" in usermode
     and "ipc_syscall_numbers_are_additive_and_ipc_errors_are_stable" in usermode
     and all(name in usermode for name in (
         "Sysno::IpcSendGrant", "Sysno::IpcReceiveGrant", "Sysno::IpcCancel",
         "SyscallError::NoSys",
     )),
     "D5 syscall numbers must reserve K3 IPC calls and fail closed outside K3 runtime")
need("crate::CONTROLLER_READY.load(Ordering::Acquire)" in runtime
     and "crate::with_pic(|pic| pic.unmask_irq(0))" in runtime
     and "crate::irq::IRQS" in runtime and "crate::pit::Pit::new" in runtime
     and "pit.start_periodic(100)" in runtime and "K3_TIMER_OWNER" in runtime,
     "K3 must use the shared C3 PIC/IRQ controller and a registered PIT timer")
need("fn k3_timer_irq" in runtime and "dispatch::tick(k3_local_slot())" in runtime
     and "ipc.expire_timeouts(&mut ipc_env)" in runtime
     and "fn install_k3_timer" in runtime and "fn stop_k3_timer" in runtime,
     "K3 timer interrupt must advance scheduler time and expire D6 waits")
need("sync: *mut SyncDomain<4, 96>" in runtime and "ipc: *mut K3IpcRuntime" in runtime
     and "dispatch::preempt_point_irqsafe(k3_local_slot())" in runtime
     and "let is_idle" in runtime,
     "timer-driven IPC must use serialized static state and an idle preemption point")
need("let sync_ptr = self.sync;" in runtime and "let ipc_ptr = self.ipc;" in runtime
     and "let sync_ptr = K3_SYNC_STORAGE.0.get();" in runtime
     and "let ipc_ptr = K3_IPC_STORAGE.0.get();" in runtime
     and "let sync = unsafe { &mut *sync_ptr };" in runtime,
     "K3 D6/SyncDomain mutable borrows must be formed only under the scheduler lock")
need("fn release_runtime_state" in runtime and "fn release_process_env" in runtime
     and runtime.count("release_runtime_state(processes, env);") >= 7
     and runtime.count("release_process_env(env);") >= 3,
     "K3 syscall/fault continuations must release mutable process-state borrows before switching stacks")
qemu = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
need("qemu-system-x86_64" in qemu and '"pc", "q35"' in qemu and "returncode != 33" in qemu
     and "dual-process CR3 handoff and isolation ok" in qemu
     and "D5 ProcessTable owns two processes and two user threads" in qemu
     and "D5 ProcessTable exit/reap/reclaim ok" in qemu
     and "K3 D6 IPC send/block/wake/resume accepted" in qemu
     and "K3 D6 IPC receive blocked on B's private kernel stack" in qemu
     and "K3 process A blocks on IPC handoff using its own kernel stack" in qemu
     and "K3 live IPC request sent with moved capability" in qemu
     and "K3 live IPC request received; transferred rights verified" in qemu
     and "K3 denied IPC send with receive-only capability" in qemu
     and "K3 process B transferred CANCEL capability to process A" in qemu
     and "K3 IPC CANCEL capability received by process A" in qemu
     and "K3 unauthorized IPC CANCEL denied by capability rights" in qemu
     and "K3 live IPC cancellation woke blocked receiver" in qemu
     and "K3 live IPC capability handle closed and revoked" in qemu
     and "K3 stale IPC capability rejected after close" in qemu
     and "K3 PIT timer connected to scheduler and D6 IPC timeouts" in qemu
     and "K3 timed D6 IPC receive blocked on B's private kernel stack" in qemu
     and "K3 process B timed IPC receive expired on timer tick" in qemu
     and "K3 process A resumed after timed scheduler sleep" in qemu
     and "K3 per-process kernel stacks distinct and switched ok" in qemu
     and "K3 per-process kernel stacks switched and reclaimed" in qemu
     and "K3 user fault isolated; surviving process A resumed" in qemu
     and "user write syscall accepted: process-A" in qemu
     and "user write syscall accepted: process-B" in qemu,
     "dispatcher-backed dual-process ring-3 QEMU acceptance runner missing")

fixture = (ROOT / "src/k3/fixtures/ring3_smoke.S").read_text(encoding="utf-8")
need("0x00600000" in fixture and "0x00601000" in fixture and "0x00602000" in fixture
     and "mov rax, 5" in fixture and "mov rax, 6" in fixture and "0xCAFE" in fixture
     and "0x0000800000000000" in fixture and "0x4B335F50524F4341" in fixture
     and "mov r10, [rbx + 8]" in fixture and "mov rax, 7" in fixture
     and "cmp rax, -1" in fixture and "mov r10, 0xDEADBEEF" in fixture
     and "mov rax, 8" in fixture and "mov r10, 5" in fixture and "cmp rax, -110" in fixture
     and "mov rax, 9" in fixture and "mov rax, 10" in fixture and "mov rax, 11" in fixture
     and "cmp rax, -125" in fixture and "mov rdi, [rbx + 16]" in fixture
     and "mov rax, 12" in fixture and "cmp rax, -9" in fixture
     and "mov rax, 0xFFFFFFFF" in fixture and "cmp rax, -38" in fixture
     and "mov rax, 2" in fixture and "mov rdi, 10" in fixture
     and "ud2" in fixture and "xor rdi, rdi" in fixture,
     "two-process fixture must block in D6 receive, transfer a capability, fault B and exit A")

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
downstream_overlay = (
    os.environ.get("EUK_ALLOW_DOWNSTREAM_OVERLAY") == "1"
    or os.environ.get("GITHUB_HEAD_REF") == "euk/k2-runtime-acceptance-completion"
    or os.environ.get("GITHUB_HEAD_REF") == "euk/k5-security-recovery-release"
    or os.environ.get("GITHUB_HEAD_REF") == "repair/k5-ci-postmerge-2026-12-15"
    or os.environ.get("GITHUB_HEAD_REF") == "euk/k-service-userspace-services"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-final-build-completion-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-k3-process-runtime-completion"
    or os.environ.get("GITHUB_REF_NAME") == "delivery/euk-final-build-completion-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") == "delivery/euk-k3-current-main-validation-2026-12-17"
    or os.environ.get("GITHUB_REF_NAME") == "delivery/euk-k3-current-main-validation-2026-12-17"
    or os.environ.get("GITHUB_HEAD_REF") in ("nebula/final-kernel-consolidation-2026-12-20", "nebula/final-acceptance-retirement-2026-12-20")
    or os.environ.get("GITHUB_REF_NAME") in ("nebula/final-kernel-consolidation-2026-12-20", "nebula/final-acceptance-retirement-2026-12-20")
)
if not downstream_overlay and "Nebula-Kernel/Source/EUK/K3_MANIFEST.json" in changed:
    need(changed <= (expected_new | expected_modified),
         "changed-path scope mismatch: " + repr(sorted(changed - (expected_new | expected_modified))))
elif not downstream_overlay:
    # K3 is already merged on main. On unrelated downstream PRs, keep every
    # K3 static/runtime contract check but do not demand replay of its delivery diff.
    print("K3 post-merge audit mode: implementation inventory already belongs to the base.")
head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")
if head == "omni/remove-serenity-kernel-2026-12-18":
    deleted_kernel = set(subprocess.check_output(
        ["git", "diff", "--name-only", "--diff-filter=D", "origin/main...HEAD", "--", "Kernel/"],
        cwd=REPO, text=True,
    ).splitlines())
    changed = [path for path in changed if path not in deleted_kernel]
need(not any(path.startswith("Kernel/") for path in changed), "protected Kernel/ changed")
need(not any(path.startswith("Nebula-Kernel/Source/EUK/docs/") for path in changed),
     "documentation must remain in EXILE-OS-DOCUMENTATION")

print("K3 architecture runtime audit PASS: D5 process isolation, dispatcher-owned per-thread kernel stacks, CR3/TSS/SYSCALL stack switching, D6 capability transfer and process-local fault recovery are wired behind opt-in runtime.")
print("K3 pc/q35 single-/two-vCPU runtime evidence is recorded; full acceptance remains blocked by AP process scheduling/migration, exhaustive multi-process stress and physical-hardware evidence.")
