#!/usr/bin/env python3
"""K4 dependency/ownership audit; full SMP process and driver acceptance remain gated."""
from pathlib import Path
import json
import ast
import re

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src"
DOCS = ROOT / "docs"


def need(ok, message):
    if not ok:
        raise SystemExit("K4 audit FAILED: " + message)


def read(path):
    need(path.is_file(), "missing " + str(path.relative_to(REPO)))
    return path.read_text(encoding="utf-8")


def main():
    manifest = json.loads(read(ROOT / "K4_MANIFEST.json"))
    need(manifest["milestone"] == "K4-HARDWARE-AND-MULTICORE", "wrong milestone")
    need(manifest["status"] in {"architecture-validation-foundation", "smp-qemu-runtime-matrix-passed-cross-cpu-process-teardown-pending", "smp-qemu-runtime-matrix-passed-cross-cpu-process-teardown-focused-passed; AP-offline-device-hardware-acceptance-pending"}, "runtime completion overclaimed")
    need(manifest["runtime_activation"] == "blocked", "K4 activation must remain gated")
    need(set(manifest["prerequisites"]) == {
        "K2-MEM", "K2-TRAP", "K2-SCHED", "K3-PROC", "K3-ABI"
    }, "K4 prerequisite set changed")
    need(manifest["new_file_count"] == 5, "K4 legacy manifest inventory changed")
    need(set(manifest.get("validation_scripts", [])) == {
        "Nebula-Kernel/Source/EUK/scripts/test_k4_device_boundaries.py",
    }, "K4 device validation script inventory mismatch")
    need((ROOT / "scripts/test_k4_device_boundaries.py").is_file(),
         "K4 device boundary test runner missing")
    expected_k4 = {"Nebula-Kernel/Source/EUK/src/k4/mod.rs", "Nebula-Kernel/Source/EUK/src/k4/device_admission.rs", "Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs", "Nebula-Kernel/Source/EUK/src/k4/mmio_ownership.rs", "Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs", "Nebula-Kernel/Source/EUK/src/k4/driver_lifecycle.rs", "Nebula-Kernel/Source/EUK/src/k4/driver_fault.rs"}
    need(set(manifest.get("extension_paths", [])) == expected_k4, "K4 device extension inventory mismatch")
    need(set(manifest.get("smp_adapter_paths", [])) == {
        "Nebula-Kernel/Source/EUK/src/k4/cpu_lifecycle.rs",
        "Nebula-Kernel/Source/EUK/src/k4/per_cpu_scheduler.rs",
        "Nebula-Kernel/Source/EUK/src/k4/irq_synchronization.rs",
        "Nebula-Kernel/Source/EUK/src/k4/ipi_coordinator.rs",
        "Nebula-Kernel/Source/EUK/src/k4/tlb_shootdown_runtime.rs",
        "Nebula-Kernel/Source/EUK/src/k4/cross_cpu_teardown.rs",
        "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs",
        "Nebula-Kernel/Source/EUK/src/k4/cpu_offline.rs",
    }, "K4 SMP adapter inventory mismatch")

    need(manifest["production_source_modified"] is True, "K4 source integration must be recorded")
    need(manifest["kernel_module_graph_changed"] is True, "K4 opt-in module graph must be recorded")
    need(manifest["default_boot_path_changed"] is False, "default boot path must remain unchanged")

    # The K4 SMP runtime is owned by the existing C5 implementation. Verify that the
    # opt-in build flag reaches the real AP startup and multi-CPU scheduler path, and
    # that the existing QEMU runner asserts hardware-backed multicore evidence.
    kernel = read(ROOT / "src/kernel.rs")
    build = read(ROOT / "scripts/build.py")
    boot_test = read(ROOT / "scripts/boot_test.py")
    startup = read(SRC / "smp/startup.rs")
    ipi = read(SRC / "smp/ipi.rs")
    shootdown = read(SRC / "smp/shootdown.rs")
    need("a.smp" in build and "euk_smp" in build, "opt-in SMP build flag missing")
    need("#[cfg(euk_smp)]" in kernel and "smp_boot::run(smp_madt.expect(\"SMP MADT was discovered before U2\"), regions, info, address, length)" in kernel,
         "opt-in kernel boot path does not invoke the existing SMP runtime")
    u2_template = read(SRC / "u2/kernel_template.rs")
    u2_mapping = read(SRC / "u2/mapping_apply.rs")
    u2_verify = read(SRC / "u2/verification.rs")
    need("map_large_uncached" in u2_template and "0xFEE0_0000" in u2_template
         and "PWT" in u2_mapping and "PCD" in u2_mapping and "APIC_MMIO_BASE" in u2_verify,
         "high-half U2 root must retain the uncached local-APIC MMIO window for K4 AP startup")
    need("mark_u2_window_ready" in kernel, "K4 must publish the verified U2 APIC MMIO mapping before AP startup")
    need("__hh_stack_top" in kernel and "addr_of!(__hh_stack_top)" in kernel and "ap_stack_map_limit" in kernel,
         "high-half AP stacks must be bounded by the mapped kernel-image end, not the physical identity-map limit")

    startup = read(SRC / "smp/startup.rs")
    entry = read(SRC / "arch/x86_64/entry.S")
    need("PARAM_BASE: u64 = 0x9000" in startup and "TRAMPOLINE_REGION_LEN: u64 = 0x2000" in startup
         and "write_volatile(PARAM_BASE as *mut Params, p)" in startup
        and "write_bytes(dst, 0, 4096)" in startup
        and "write_bytes(PARAM_BASE as *mut u8, 0, 4096)" in startup,
         "AP trampoline parameters must occupy a separate writable/NX identity page")
    need(".set AP_PARAM_BASE, 0x9000" in entry and "ap_param_block" not in entry,
         "AP trampoline assembly must read parameters from the separate data page")
    need("cfg!(euk_smp) && pa == 0x8000" in u2_template and "PERMS_TEXT" in u2_template
         and "AP_TRAMPOLINE_BASE" in u2_verify and "l.executable()" in u2_verify,
         "only the opt-in AP trampoline code page may be executable in the U2 identity window")
    need("smp_boot::prepare_trampoline(regions, info, address, length)" in kernel
         and kernel.index("smp_boot::prepare_trampoline") < kernel.index("hh::activate::<32>"),
         "AP trampoline bytes must be installed before the U2 root makes the code page RX")
    need("pub fn run(n_online: usize, map_limit: u64)" in kernel
         and "StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, map_limit)" in kernel
         and "#[cfg(not(euk_k3_runtime))]" in kernel and "sched_smp::run(topo.count(), ap_stack_map_limit)" in kernel,
         "high-half SMP scheduler stacks must use the mapped kernel-image bound, not the low identity limit")
    need(kernel.index("super::u4_run(outcome.root)") < kernel.index("super::smp_boot::run("),
         "high-half SMP startup must follow U4 IDT/GDT/TSS installation")
    need("startup::start_all(&mut plat" in kernel and "startup::install_trampoline()" in kernel,
         "SMP boot path must install the AP trampoline and start APs")
    need("pub fn start_all" in startup and "send_init" in startup and "send_sipi" in startup,
         "existing AP startup state machine missing")
    need("pub fn dispatch(vector: u8)" in ipi and "IPI_TLB_SHOOTDOWN" in ipi,
         "existing IPI routing/dispatch owner missing")
    need("pub fn shootdown(req: Request, targets: u64)" in shootdown and "pending" in shootdown,
         "existing cross-CPU TLB acknowledgement owner missing")
    for marker in ("('pc',1)", "('pc',2)", "('pc',4)", "('q35',2)", "('q35',4)",
                   "EUK: SMP startup ok", "EUK: SMP tlb shootdown ok",
                   "EUK: SMP fpu isr-transparent ok", "EUK: SMP sched ok cpus="):
        need(marker in boot_test, "SMP QEMU matrix evidence missing: " + marker)

    register = json.loads(read(DOCS / "K1_DEPENDENCY_REGISTER.json"))
    milestones = {item["id"]: item for item in register["milestones"]}
    need({"K4-SMP", "K4-DEV"} <= set(milestones), "K1 K4 milestones missing")
    need(set(milestones["K4-SMP"]["depends_on"]) == {"K2-SCHED", "K3-PROC"},
         "K4-SMP dependency contract changed")
    need(set(milestones["K4-DEV"]["depends_on"]) == {"K2-TRAP", "K3-ABI"},
         "K4-DEV dependency contract changed")

    kernel = read(SRC / "kernel.rs")
    need("mod smp;" in kernel and "euk_smp" in kernel,
         "existing SMP module/runtime gate missing")
    need("#[cfg(euk_k4)]" in kernel and "mod k4;" in kernel, "K4 device module must remain opt-in")
    build = read(ROOT / "scripts" / "build.py")
    need("--k4" in build and "euk_k4" in build, "K4 build flag/cfg missing")
    need("a.k4_smp = True" in build and "euk_k4_smp" in build, "K4 must compile SMP adapters without enabling euk_smp")
    need("pub mod cpu_lifecycle" in read(SRC / "k4/mod.rs") and "#[cfg(euk_k4_smp)]" in read(SRC / "k4/mod.rs"), "K4 SMP adapters must remain separately gated")
    k4 = SRC / "k4"
    for name in ("mod.rs", "device_admission.rs", "device_capabilities.rs", "mmio_ownership.rs", "dma_policy.rs", "driver_lifecycle.rs", "driver_fault.rs"):
        source = read(k4 / name)
        need("std::" not in source and "alloc::" not in source, "K4 adapter must remain no_std: " + name)
    require_text = {
        "mod.rs": "K4_DEVICE_HARDWARE_READY: bool = false",
        "dma_policy.rs": "DMA_DEFAULT_DENY: bool = true",
        "driver_fault.rs": "AUTOMATIC_DRIVER_RESTART_ENABLED: bool = false",
        "mmio_ownership.rs": "pub fn map<M: MmioPageMapper>",
    }
    for name, token in require_text.items():
        need(token in read(k4 / name), "K4 fail-closed boundary missing: " + name)
    need("is_isolated_user_service" in read(k4 / "driver_lifecycle.rs"),
         "driver lifecycle must require an isolated user-service proof")
    need("device_is_iommu_isolated" in read(k4 / "dma_policy.rs"),
         "DMA admission must require per-device IOMMU evidence")

    mmio = read(k4 / "mmio_ownership.rs")
    need("pub fn unmap<M: MmioPageMapper>" in mmio and "into_handle" in mmio
         and "RollbackFailed" in mmio and "PartialUnmap" in mmio,
         "K4 MMIO mapping must retain ownership through retryable cleanup")
    g2_mmio = read(SRC / "g2/mmio.rs")
    need("pub struct E3MmioMapper" in g2_mmio and "UncachedPatConfigured" in g2_mmio
         and "MapOwnership::Borrowed" in g2_mmio and "execute:false" in g2_mmio.replace(" ", "")
         and "user:false" in g2_mmio.replace(" ", ""),
         "K4 MMIO must reuse the real uncached supervisor NX E3 mapper")
    smp = SRC / "smp"
    for name in ("cpu_local.rs", "startup.rs", "ipi.rs", "shootdown.rs",
                 "ticket_lock.rs", "fpu.rs", "timer.rs"):
        read(smp / name)
    for name in ("cpu_lifecycle.rs", "cpu_offline.rs", "per_cpu_scheduler.rs", "irq_synchronization.rs",
                 "ipi_coordinator.rs", "tlb_shootdown_runtime.rs", "cross_cpu_teardown.rs"):
        source = read(SRC / "k4" / name)
        need("std::" not in source and "alloc::" not in source, "K4 SMP adapter must remain no_std: " + name)
    lifecycle = read(SRC / "k4/cpu_lifecycle.rs")
    offline = read(SRC / "k4/cpu_offline.rs")
    need("start_all" in lifecycle and "OfflineAdapter" in lifecycle and "stop_idle_ap" in lifecycle
         and "restart_stopped_ap" in lifecycle and "cluster.end_drain" in lifecycle,
         "K4 AP lifecycle must expose the concrete offline and restart adapters")
    startup = read(smp / "startup.rs")
    cpu_local_source = read(smp / "cpu_local.rs")
    for token in ("fn reset_stopped", "CpuState::Stopped", "p.reset_stopped(cpu, apic_id)",
                  "INIT must reset that execution context before any stack/GDT/TSS memory is reused",
                  "stopped_ap_restarts_only_after_platform_rearm_and_checks_in",
                  "stopped_ap_rearm_failure_leaves_it_stopped_without_sending_ipis"):
        need(token in startup, "K4 AP restart protocol missing: " + token)
    for token in ("pub fn reset_prepared_ap", "PREPARED[i].store(false", "s.set_active_cr3(0)"):
        need(token in cpu_local_source, "AP descriptor/slot reinitialization missing: " + token)
    restart = startup[startup.find("if restarting {"):startup.find("} else {", startup.find("if restarting {"))]
    need(restart.find("p.send_init(apic_id)") < restart.find("p.prepare(cpu, apic_id)"),
         "AP restart must INIT-reset before rebuilding a possibly active stack")
    need("slot.set_active_cr3(read_cr3()" in startup,
         "AP must publish its active kernel CR3 before check-in")
    for token in ("pub fn offline_cpu", "OfflinePhase::Draining", "OfflinePhase::StopRequested",
                  "StopDeliveryUncertain", "wait_stopped", "scheduler_load", "live_threads",
                  "snapshot.active_cr3 != snapshot.kernel_cr3", "current_thread", "InterruptContextActive"):
        need(token in offline, "K4 AP offline safety protocol missing: " + token)
    need("cpu_offline.rs" in read(ROOT / "scripts/test_k4.py")
         and "stop_delivery_error_and_timeout_never_republish_cpu_online" in offline,
         "K4 offline protocol host regressions are not wired into CI")
    ipi_source = read(SRC / "smp/ipi.rs")
    need("CpuState::Draining" in ipi_source and "CpuState::StopRequested" in ipi_source,
         "SMP stop IPI must only target an AP in its explicit offline transition")
    dispatch_source = read(SRC / "dispatch.rs")
    for token in ("pub fn begin_drain", "pub fn end_drain", "pub fn live_threads", "CpuDraining", "CpuBusy",
                  "accepting_work.load(Ordering::Acquire)"):
        need(token in dispatch_source, "dispatcher drain barrier missing: " + token)

    need("preempt" in read(SRC / "k4/per_cpu_scheduler.rs"), "K4 per-CPU preemption bridge missing")
    process_scheduler = read(SRC / "k4/process_scheduler.rs")
    for token in ("pub struct ProcessPlacement", "pub struct ProcessThread",
                  "pub fn create_process_thread", "pub fn wake_process_thread",
                  "allowed_cpus", "create_in_space_on"):
        need(token in process_scheduler, "K4 process-aware scheduling boundary missing: " + token)
    for token in ("cluster.wake_in_space(thread.owner, thread.address_space)",
                  "AddressSpaceMismatch", "fn validate_process_identity",
                  "process_identity_rejects_empty_pid_and_kernel_address_space"):
        need(token in process_scheduler, "K4 process-thread ownership validation missing: " + token)
    dispatch_source = read(SRC / "dispatch.rs")
    need("pub fn wake_in_space(" in dispatch_source,
         "dispatcher must atomically validate address-space identity and wake under one owner lock")
    need("process_wake_rejects_address_space_mismatch_before_touching_runqueue" in dispatch_source,
         "dispatcher must test that mismatched process wake leaves the target runqueue unchanged")
    k4_runner_source = read(ROOT / "scripts/test_k4.py")
    need('src/k4/process_scheduler.rs' in k4_runner_source
         and "affinity_and_wake_are_bound_to_the_process_address_space" in k4_runner_source,
         "K4 host runner must compile and exercise process-scheduler placement/wake policy")
    need("pub mod process_scheduler" in read(SRC / "k4/mod.rs")
         and "#[cfg(euk_k4_smp)]" in read(SRC / "k4/mod.rs"),
         "process scheduling adapter must remain behind the opt-in K4 SMP cfg")
    need("pub fn create_in_space_on" in read(SRC / "dispatch.rs"),
         "dispatcher must preserve process address-space identity on per-CPU creation")
    need("KERNEL_ADDRESS_SPACE" in process_scheduler and "NoEligibleCpu" in process_scheduler,
         "process scheduling must reject invalid address spaces and empty CPU affinity")

    need("TicketLock" in read(SRC / "k4/irq_synchronization.rs"), "K4 IRQ-safe synchronization bridge missing")
    need("crate::smp::ipi" in read(SRC / "k4/ipi_coordinator.rs"), "K4 IPI coordinator must reuse SMP owner")
    need("crate::smp::shootdown" in read(SRC / "k4/tlb_shootdown_runtime.rs"), "K4 TLB runtime must reuse SMP shootdown")
    need("remote_tlb_acknowledged" in read(SRC / "k4/cross_cpu_teardown.rs"), "cross-CPU teardown must require remote TLB acknowledgement")
    teardown_test = read(SRC / "k4/cross_cpu_teardown.rs")
    need("may_reclaim" in teardown_test and "acknowledged: false" in teardown_test and "assert!(may_reclaim" in teardown_test,
         "cross-CPU reclamation must exercise both deny and allow outcomes")
    k4_runner = read(ROOT / "scripts/test_k4.py")
    need("e4/generation.rs" in k4_runner and "cross_cpu_teardown.rs" in k4_runner,
         "K4 host runner must compile and execute the reclamation gate tests")

    # The K4 reclamation bridge is connected to the existing D5/K3 process owner.
    cpu_local = read(SRC / "smp/cpu_local.rs")
    need("pub active_cr3: AtomicU64" in cpu_local and "set_active_cr3" in cpu_local,
         "per-CPU active CR3 publication missing")
    need("active_address_space_roots_are_cpu_local" in cpu_local,
         "per-CPU active-root isolation test missing")
    cr3_switch = read(SRC / "k3/cr3_switch.rs")
    need("set_active_cr3(cr3)" in cr3_switch and "#[cfg(euk_k4_smp)]" in cr3_switch,
         "successful CR3 transitions are not published to per-CPU ownership")
    need("lock_address_space_transitions" in cr3_switch,
         "CR3 activation must share the K4 reclamation transition lock")
    reclaim = read(SRC / "k4/cross_cpu_teardown.rs")
    need("active_cpu_mask" in reclaim and "cpu_local::online_mask()" in reclaim,
         "K4 reclaim gate must inspect every online CPU active root")
    need("invalidate_before_reclaim" in reclaim and "shootdown::shootdown" in reclaim,
         "K4 reclaim gate must execute acknowledged remote TLB invalidation")
    need("lock_address_space_transitions" in reclaim and "TransitionBusy" in reclaim,
         "K4 reclamation must serialize against address-space activation")
    need("invalidate_before_reclaim_locked" in reclaim,
         "K4 must expose a guarded reclaim operation for the full destruction critical section")
    d5_process = read(SRC / "d5/process.rs")
    runtime = read(SRC / "k3/runtime.rs")
    need("destroy_address_space" in d5_process and "destroy_address_space" in runtime
         and "invalidate_before_reclaim_locked" in runtime,
         "D5 must hold the CR3 transition guard through final address-space destruction")
    destroy_start = runtime.index("fn destroy_address_space")
    destroy_end = runtime.index("\n    fn kill_thread", destroy_start)
    destroy_body = runtime[destroy_start:destroy_end]
    need(destroy_body.index("invalidate_before_reclaim_locked") < re.search(r"space\s*\.\s*destroy\s*\(", destroy_body).start(),
         "K4 must complete acknowledged shootdown before freeing address-space frames")
    process = read(SRC / "d5/process.rs")
    need("TlbUncertain" in process and "self.address_space_active(cr3)" in process
         and "self.invalidate_address_space(cr3)" in process,
         "D5 must refuse address-space destruction without all-CPU inactivity and TLB acknowledgement")
    runtime = read(SRC / "k3/runtime.rs")
    need("cross_cpu_teardown::active_on_any_cpu" in runtime
         and "cross_cpu_teardown::invalidate_before_reclaim" in runtime,
         "K3 ProcessEnv must connect D5 reclamation to the K4 hardware gate")
    need("a.k3_runtime and a.k4_smp" in build,
         "high-half SMP must remain restricted to the explicit K3/K4 integration profile")
    k3_qemu = read(ROOT / "scripts/test_k3_ring3_qemu.py")
    need('"--k3-runtime", "--k4", "--smp"' in k3_qemu
         and "EUK: K4 remote TLB shootdown acknowledged before address-space reclaim" in k3_qemu,
         "K4 remote-reclamation QEMU profile/evidence is missing")

    scheduler_adapter = read(SRC / "k4/per_cpu_scheduler.rs")
    need("crate::dispatch::{Cluster, ClusterError, GHandle}" in scheduler_adapter
         and "pub fn create_balanced" in scheduler_adapter
         and "pub fn rebalance_unstarted" in scheduler_adapter
         and "pub fn migrate_unstarted" in scheduler_adapter
         and "pub fn wake_owned" in scheduler_adapter
         and "never-run Ready threads" in scheduler_adapter,
         "K4 per-CPU adapter must use the existing dispatcher, placement, balancing, migration and remote-wake owners")
    need("crate::k4::per_cpu_scheduler::rebalance_unstarted" in kernel
         and "crate::k4::per_cpu_scheduler::create_balanced" in kernel
         and "crate::k4::per_cpu_scheduler::wake_owned" in kernel,
         "K4 adapter is not exercised by the SMP scheduler runtime")
    need("'--smp','--k4'" in boot_test,
         "1/2/4-vCPU QEMU regression must compile and exercise the K4 scheduler adapter")

    for name in ("i1", "j1", "j2", "j3", "j4"):
        need((SRC / name / "mod.rs").is_file(), "existing device/IRQ owner missing: " + name)

    pipeline = read(ROOT.parents[2] / ".github" / "workflows" / "pipeline.yml")
    euk_action = read(ROOT.parents[2] / ".github" / "actions" / "euk" / "action.yml")
    test_action = read(ROOT.parents[2] / ".github" / "actions" / "test" / "action.yml")
    need("uses: ./.github/actions/euk" in pipeline and "uses: ./.github/actions/test" in pipeline,
         "staged CI pipeline must wire EUK validation and runtime stages")
    need("audit_k4.py" in euk_action and "test_k4_device_boundaries.py" in euk_action
         and "--k4 --smp" in euk_action and "scripts/test.py" in euk_action,
         "K4 audit, host tests and opt-in SMP compile must run in the EUK stage")
    need("scripts/boot_test.py" in test_action and "test_k3_ring3_qemu.py" in test_action,
         "K4 multicore QEMU acceptance must run in the staged runtime action")
    doc = read(DOCS / "K4_HARDWARE_MULTICORE.md")
    for phrase in ("IOMMU", "remote TLB shootdown", "physical-hardware support",
                   "Default boot regression"):
        need(phrase in doc, "required K4 boundary/evidence text missing: " + phrase)

    ast.parse(read(ROOT / "scripts/audit_k4.py"), filename="audit_k4.py")
    ast.parse(read(ROOT / "scripts/test_k4.py"), filename="test_k4.py")
    ast.parse(read(ROOT / "scripts/test_k4_device_boundaries.py"), filename="test_k4_device_boundaries.py")
    ast.parse(read(ROOT / "scripts/test_k3_ring3_qemu.py"), filename="test_k3_ring3_qemu.py")
    print("K4 dependency and ownership audit passed.")
    print("K4 multi-vCPU QEMU and focused cross-CPU process reclamation are evidenced; AP offline/recovery, full device/IOMMU lifecycle and physical-hardware acceptance remain blocked.")


if __name__ == "__main__":
    main()
