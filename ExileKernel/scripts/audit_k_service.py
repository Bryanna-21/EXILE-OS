#!/usr/bin/env python3
"""Fail-closed source audit for the K-SERVICE implementation boundary."""
from pathlib import Path
import json
import re

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent

def need(condition, message):
    if not condition:
        raise SystemExit("K-SERVICE audit FAILED: " + message)

module = (ROOT / "src/k_service/mod.rs").read_text(encoding="utf-8")
spawn = (ROOT / "src/k_service/spawn.rs").read_text(encoding="utf-8")
runtime = (ROOT / "src/k_service/runtime.rs").read_text(encoding="utf-8")
build = (ROOT / "scripts/build.py").read_text(encoding="utf-8")
kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
manifest = json.loads((ROOT / "K_SERVICE_MANIFEST.json").read_text(encoding="utf-8"))


def _flat(text):
    return re.sub(r"\s+", "", text)


_spawn_flat = _flat(spawn)


def in_spawn(*needles):
    """True when every needle occurs in spawn.rs, ignoring all whitespace.

    The lint job runs rustfmt over changed modules, which may wrap a long call across
    several lines; the audit must verify the call, not the line layout.
    """
    return all(_flat(needle) in _spawn_flat for needle in needles)


need("ProcessTable" in module and "ProcHandle" in module and "Pid" in module,
     "service identity must bind to D5 process identities")
need("pub fn reserve(" in module and "pub fn bind_reservation(" in module
     and "pub fn abort_reservation(" in module and "pub fn restart_permitted(" in module,
     "service identity must be reserved before thread creation and safely retired on failed launch")
need("pub fn launch_registered_service" in runtime
     and "pub fn launch_registered_restart" in runtime
     and "pub struct D6RestartBridge" in runtime
     and "pub trait ServiceIpcBackend" in runtime
     and "rollback_start(" in runtime
     and "authorize_service_restart" in runtime
     and "service_process_exited" in runtime,
     "generic service startup/restart must transactionally compose D5 ELF launch with D6 process, directory, listener and restart ownership")
need("mod runtime;" in module and "pub use runtime" in module,
     "generic D5/D6 service runtime must be part of the K-SERVICE module")
need(in_spawn("ProcessTable<P>", ".spawn_elf(env", ".add_thread(process, thread",
              ".prepare_launch(process, thread"),
     "service launch must load an ELF, attach a real scheduler thread and prepare its ring-3 frame through D5")
need(in_spawn("discard_unowned_thread", "ExitStatus::Code(-1)", "processes.exit(env, process"),
     "partial service startup must roll back its scheduler thread and D5-owned address space")
need(in_spawn("launch_due_restart", "spawn_elf_service(", "services.bind_restart(request",
              "services.mark_running(request.id"),
     "controlled restart must create a replacement D5 ELF process and rebind the existing service identity")
need("ProcState::Zombie" in module and "ProcessNotReaped" in module
     and "mark_start_failed" in module,
     "supervision must wait for D5 to finish process/thread/address-space reclamation, including failed startup")
need("max_restarts" in module and "initial_backoff" in module and "max_backoff" in module and
     "saturating_add" in module and "due_restart" in module,
     "restart policy must be bounded and use saturating backoff deadlines")
need("generation" in module and "ServiceError::Stale" in module and
     "checked_add(1)" in module,
     "service identity must reject stale generations and retire exhausted slots safely")
capability = (ROOT / "src/k_service/capability.rs").read_text(encoding="utf-8")
need("ipc.procs.get_mut(service)?" in capability and ".grant(&mut ipc.caps, &mut ipc.objects, resource, rights)" in capability
     and "rights.is_subset_of(delegable)" in capability and "Rights::ALL" in capability,
     "service startup capabilities must be D6-minted, process-quota charged, resource-scoped and rights-bounded")
need("ipc.caps.revoke_subtree" in capability and "detach(handle)" in capability
     and "grant_service_capabilities" in capability and "RollbackFailed" in capability
     and "revoke_service_capabilities" in capability,
     "service termination must use kernel-authorized D6 capability subtree revocation and transactional startup rollback")
need("--k-service" in build and "euk_k_service" in build and
     "mod k_service;" in kernel and "default boot" in build,
     "K-SERVICE must be opt-in and must not alter the default boot path")
need(manifest["status"] == "implementation-foundation-not-acceptance",
     "manifest must not overstate unfinished ring-3 service integration")
need("passed on pc and q35" in manifest["validation"]["ring3_echo_service"]
     and "static two-process" in manifest["validation"]["ring3_echo_service"],
     "manifest must record pc/q35 evidence while limiting it to the static ring-3 EchoService fixture")
need("passed for the static ring-3 fixture" in manifest["validation"]["capability_policy_runtime"]
     and "D5/D6 generic" in manifest["validation"]["supervised_restart_runtime"]
     and "not wired into K3" in manifest["validation"]["supervised_restart_runtime"],
     "manifest must distinguish generic kernel-side launch/restart tests from missing K3 runtime wiring")
k3_ipc = (ROOT / "src/k3/ipc_runtime.rs").read_text(encoding="utf-8")
k3_runtime = (ROOT / "src/k3/runtime.rs").read_text(encoding="utf-8")
ring3_fixture = (ROOT / "src/k3/fixtures/ring3_smoke.S").read_text(encoding="utf-8")
qemu = (ROOT / "scripts/test_k3_ring3_qemu.py").read_text(encoding="utf-8")
need("ServiceManager" in k3_ipc and "initialize_service_directory" in k3_ipc
     and "register_listener_service" in k3_ipc and "connect_service" in k3_ipc
     and "accept_service" in k3_ipc and "service_process_exited" in k3_ipc,
     "K3 must compose the existing D6 service registry and connection broker")
need("ServiceIpcBackend" in k3_ipc and "authorize_service_restart" in k3_ipc
     and "ServiceIpcBackend<Env<'a, N, S>> for K3IpcRuntime" in k3_ipc,
     "K3IpcRuntime must implement the production D6 adapter for generic K-SERVICE startup and restart")
k3_host_runner = (ROOT / "scripts/test_k3_ipc_runtime.py").read_text(encoding="utf-8")
need("audit_k_service.py" in k3_host_runner and "test_k_service.py" in k3_host_runner
     and '"--k-service"' in k3_host_runner,
     "the existing required K3 CI runner must execute K-SERVICE audit, host tests and no_std build")
need("register_listener_service(" in k3_runtime and "connect_service(" in k3_runtime
     and "accept_service(" in k3_runtime and "Rights::REGISTER" in k3_runtime
     and "Rights::LOOKUP" in k3_runtime and "NoRestart" in k3_runtime,
     "the K3 ring-3 service fixture must register, connect, enforce directory rights and notify crash supervision")
need("mov rax, 5" in ring3_fixture and "mov rax, 6" in ring3_fixture
     and ".echo_shift:" in ring3_fixture and "ud2" in ring3_fixture,
     "the ring-3 service fixture must receive a request, echo its payload, send a response and exercise fault containment")
need("K-SERVICE ring-3 EchoService request/response completed" in qemu
     and "K-SERVICE EchoService crash detected; D6 process resources revoked" in qemu
     and '"pc", "q35"' in qemu
     and '"--k3-runtime", "--k-service"' in qemu
     and '"--k3-runtime", "--k4", "--smp", "--k-service"' in qemu,
     "pc/q35 QEMU must compile K-SERVICE and require real ring-3 EchoService response and crash-cleanup evidence")
print("K-SERVICE source audit passed: D5-backed ELF launch, rollback, bounded supervisor state, generation checks and honest acceptance boundaries.")
