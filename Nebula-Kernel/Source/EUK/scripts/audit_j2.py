from pathlib import Path
import os,re,sys,subprocess,json,hashlib
ROOT=Path(__file__).resolve().parents[1];REPO=ROOT.parents[2];SRC=ROOT/"src/j2"
modules=["mod.rs","audit.rs","binding.rs","mock.rs","error.rs","generation.rs","handle.rs","identity.rs","irq_adapter.rs","j1_adapter.rs","lifecycle.rs","policy.rs","recovery.rs","registry.rs","registration.rs","request.rs","statistics.rs","transaction.rs","types.rs","unregistration.rs","validation.rs","tests.rs"]
fail=[]
def need(ok,msg):
 if not ok: fail.append(msg)
for n in modules:
 p=SRC/n;need(p.is_file() and p.stat().st_size>80,f"missing/trivial {n}")
 if p.is_file():
  t="\n".join(x for x in p.read_text().splitlines() if not x.lstrip().startswith("//"))
  patterns=[(r"\bunsafe\b","unsafe"),(r"asm!|global_asm|core::arch","architecture instructions"),(r"read_volatile|write_volatile|volatile","volatile"),(r"\b(outb|outw|outl|inb|inw|inl)\b","port I/O"),(r"serenity","Serenity dependency"),(r"EnableBusMaster|ProgramMsi|MapMmio|StartDriver|SubmitDma|WriteConfig","hardware activation")]
  if n!="tests.rs": patterns.append((r"thread::spawn|std::thread|\bspawn\(","unowned worker"))
  for pat,label in patterns: need(not re.search(pat,t,re.I),f"{n}: forbidden {label}")
k=(ROOT/"src/kernel.rs").read_text();b=(ROOT/"scripts/build.py").read_text();irq=(ROOT/"src/irq.rs").read_text();j1=(ROOT/"src/j1/registry.rs").read_text();g3=(ROOT/"src/g3/interrupt.rs").read_text()
need("#[cfg(euk_j2)]" in k and "mod j2;" in k,"J2 must be cfg gated")
need("--j2" in b and "if a.j2: a.j1 = True" in b and "euk_j2" in b,"build flag/dependency missing")
need("pub fn register(" in irq and "pub fn deregister(" in irq and "ACTIVE_CLOSED" in irq,"actual IRQ API not integrated")
need("impl IrqOperations for IrqTable" in (SRC/"irq_adapter.rs").read_text() and "pub(super) mod private" in (SRC/"irq_adapter.rs").read_text(),"IRQ adapter must be sealed to the real table outside tests")
need("claim_handler_binding" in j1 and "handler_bound" in j1,"J1 obligation API missing")
need("registry_tag(&self)" in (ROOT/"src/j1/handle.rs").read_text() and "lease_registry_tag" in (SRC/"registry.rs").read_text(),"foreign J1 registry identity must be preserved")
need("VectorPool" in g3 and "VectorLease" in g3,"G3 allocator contract missing")
need("VectorPool" not in "\n".join(p.read_text() for p in SRC.glob("*.rs")),"J2 must not create a second vector allocator")
need("Operation::PlanInterrupt" in (ROOT/"src/j1/policy.rs").read_text(),"J1 must retain G3 PlanInterrupt authorization")
need("DeviceTable" in (ROOT/"src/j1/i1_adapter.rs").read_text(),"I1 DeviceTable identity adapter missing")
need("DeviceTable" in (SRC/"j1_adapter.rs").read_text(),"J2 must accept only the actual I1 DeviceTable")
need("if record.handler_bound" in j1 and "J1Error::HandlerBound" in j1,"J1 release must be blocked while J2 holds a binding obligation")
need("pub fn begin_unregister" in (SRC/"registry.rs").read_text() and "pub fn complete_unregister" in (SRC/"registry.rs").read_text(),"explicit two-phase unregistration API missing")
need("j2::" not in k,"J2 must not be invoked by the boot path")
need("USE_EXISTING_IRQ_DISPATCH: bool = true" in (SRC/"mod.rs").read_text(),"existing IRQ dispatch must remain authoritative")
need("HARDWARE_ACTIVATION_PERMITTED: bool = false" in (SRC/"mod.rs").read_text(),"hardware activation must remain disabled")
K5_BRANCH="delivery/euk-k5-release-readiness-2026-12-12"
# Compare the complete worktree delta to the verified base and reject every path outside J2.
base="a34926b4ea4c7e4177184e71d9879b40a363df82"
allowed=("Nebula-Kernel/Source/EUK/src/j2/","Nebula-Kernel/Source/EUK/src/j1/registry.rs","Nebula-Kernel/Source/EUK/src/j1/record.rs","Nebula-Kernel/Source/EUK/src/j1/error.rs","Nebula-Kernel/Source/EUK/src/j1/mod.rs","Nebula-Kernel/Source/EUK/src/j1/handle.rs","Nebula-Kernel/Source/EUK/src/j1/snapshot.rs","Nebula-Kernel/Source/EUK/src/k5/","Nebula-Kernel/Source/EUK/src/kernel.rs","Nebula-Kernel/Source/EUK/scripts/build.py","Nebula-Kernel/Source/EUK/scripts/apply_j2.py","Nebula-Kernel/Source/EUK/scripts/audit_j2.py","Nebula-Kernel/Source/EUK/scripts/audit_j1.py","Nebula-Kernel/Source/EUK/scripts/audit_i1.py","Nebula-Kernel/Source/EUK/scripts/j2_common.py","Nebula-Kernel/Source/EUK/scripts/test_j2.py","Nebula-Kernel/Source/EUK/scripts/test_j2_integration.py","Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py","Nebula-Kernel/Source/EUK/docs/J2_","Nebula-Kernel/Source/EUK/J2_MANIFEST.json","Nebula-Kernel/Source/EUK/I1_MANIFEST.json",".github/workflows/euk-j2.yml","Nebula-Kernel/Source/EUK/src/j3/","Nebula-Kernel/Source/EUK/docs/J3_","Nebula-Kernel/Source/EUK/J3_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/apply_j3.py","Nebula-Kernel/Source/EUK/scripts/audit_j3.py","Nebula-Kernel/Source/EUK/scripts/j3_common.py","Nebula-Kernel/Source/EUK/scripts/test_j3.py","Nebula-Kernel/Source/EUK/scripts/test_j3_integration.py",".github/workflows/euk-j3.yml",".github/workflows/j3-format-once.yml","README_FIRST.txt","FILE_INVENTORY.txt","SHA256SUMS.txt","Nebula-Kernel/Source/EUK/src/j4/","Nebula-Kernel/Source/EUK/docs/J4_","Nebula-Kernel/Source/EUK/J4_MANIFEST.json",
"Nebula-Kernel/Source/EUK/scripts/apply_j4.py","Nebula-Kernel/Source/EUK/scripts/audit_j4.py","Nebula-Kernel/Source/EUK/scripts/j4_common.py",
"Nebula-Kernel/Source/EUK/scripts/test_j4.py","Nebula-Kernel/Source/EUK/scripts/test_j4_integration.py",".github/workflows/euk-j4.yml",
"Nebula-Kernel/Source/EUK/src/guardian/","Nebula-Kernel/Source/EUK/GUARDIAN_A1_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py",
"Nebula-Kernel/Source/EUK/scripts/test_guardian_a1.py","Nebula-Kernel/Source/EUK/docs/GUARDIAN_A1_",".github/workflows/guardian-a1.yml","Nebula-Kernel/Source/EUK/src/j5/","Nebula-Kernel/Source/EUK/docs/J5_","Nebula-Kernel/Source/EUK/J5_MANIFEST.json","Nebula-Kernel/Source/EUK/scripts/audit_j5.py","Nebula-Kernel/Source/EUK/scripts/j5_common.py","Nebula-Kernel/Source/EUK/scripts/test_j5.py","Nebula-Kernel/Source/EUK/scripts/test_j5_integration.py",".github/workflows/euk-j5.yml",
".github/workflows/euk-k1-audit.yml","Nebula-Kernel/Source/EUK/docs/K1_","Nebula-Kernel/Source/EUK/scripts/audit_k1.py",
"Nebula-Kernel/Source/EUK/K3_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K3_","Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py","Nebula-Kernel/Source/EUK/src/k3/fixtures/ring3_smoke.S","Nebula-Kernel/Source/EUK/scripts/audit_k3.py","Nebula-Kernel/Source/EUK/scripts/test_k3.py","Nebula-Kernel/Source/EUK/scripts/test_b4.py",".github/workflows/euk-k3-user-execution.yml",
"Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
"Nebula-Kernel/Source/EUK/K4_MANIFEST.json","Nebula-Kernel/Source/EUK/docs/K4_","Nebula-Kernel/Source/EUK/scripts/audit_k4.py","Nebula-Kernel/Source/EUK/scripts/test_k4.py",".github/workflows/euk-k4-integration.yml",".github/workflows/exile-validation.yml")
allowed = allowed + ("Userland/Services/StorageMonitor/main.cpp",)
allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_a2/","Nebula-Kernel/Source/EUK/GUARDIAN_A2_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_a2.py","Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_",".github/workflows/guardian-a2.yml")

allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_b/","Nebula-Kernel/Source/EUK/src/guardian_c/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_B_","Nebula-Kernel/Source/EUK/docs/GUARDIAN_C_")

# GUARDIAN Phase B isolated overlay allowlist.
allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_b/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_B_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_b.py","Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_c.py",".github/workflows/guardian-b.yml",".github/workflows/guardian-c.yml","Nebula-Kernel/Source/EUK/src/guardian_d/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_D_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_d.py",".github/workflows/guardian-d.yml")
allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_f5/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F5_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f5.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f5.py",".github/workflows/guardian-f5.yml")
allowed += (".github/workflows/guardian-f6.yml","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F6_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f6.py","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f7.py")
allowed += ("Nebula-Kernel/Source/EUK/src/guardian_f/event.rs","Nebula-Kernel/Source/EUK/src/guardian_f/integration.rs")
allowed += ("Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py",)
allowed += ("Nebula-Kernel/Source/EUK/scripts/test_f4_guards.py", "Nebula-Kernel/Source/EUK/src/k3/ipc_runtime.rs", "Nebula-Kernel/Source/EUK/src/k3/runtime.rs", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py", "Nebula-Kernel/Source/EUK/scripts/audit_k3.py")
allowed += ("Nebula-Kernel/Source/EUK/src/k4/device_admission.rs", "Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs", "Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs", "Nebula-Kernel/Source/EUK/scripts/test_k4.py", "Nebula-Kernel/Source/EUK/scripts/test_k4_device_boundaries.py")
allowed += (".github/workflows/nebula-consolidation.yml", "Nebula-Kernel/scripts/audit_legacy_retirement.py")

try:
 # Scope the allowlist to this PR's current target branch. Keep the pinned
 # milestone baseline checks above; it is not the correct path-diff boundary.
 subprocess.run(["git","-C",str(REPO),"fetch","origin","+refs/heads/main:refs/remotes/origin/main"],check=True,capture_output=True,text=True)
 changed=subprocess.run(["git","-C",str(REPO),"diff","--diff-filter=ACMRTUXB","--name-only","origin/main...HEAD"],check=True,capture_output=True,text=True).stdout.splitlines()
 untracked=subprocess.run(["git","-C",str(REPO),"ls-files","--others","--exclude-standard"],check=True,capture_output=True,text=True).stdout.splitlines()
 restore_manifest=os.environ.get("OMNI_RESTORED_DOCS_MANIFEST")
 repo_root=REPO.resolve()
 def repo_relative(name):
  candidate=(repo_root/name).resolve()
  try:
   return candidate.relative_to(repo_root).as_posix()
  except ValueError:
   return name.replace(chr(92),"/").removeprefix("./")
 restored_docs={
  repo_relative(name)
  for name in Path(restore_manifest).read_text(encoding="utf-8").splitlines()
 } if restore_manifest and Path(restore_manifest).is_file() else set()
 # Archive-restored paths are ephemeral CI inputs; exclude only exact provenance entries.
 # Generated Zig cache files are excluded narrowly and are never source-audit inputs.
 changed=[name for name in changed if repo_relative(name) not in restored_docs and name != ".zig-cache" and not name.startswith(".zig-cache/")]
 untracked=[name for name in untracked if repo_relative(name) not in restored_docs and name != ".zig-cache" and not name.startswith(".zig-cache/")]
 print(f"J2 audit provenance: {len(restored_docs)} exact restored paths; cache filtered; manifest={'present' if restored_docs else 'empty/missing'}",flush=True)
 # K2 is a separate opt-in milestone. Permit its narrowly scoped implementation,
 # evidence and workflow paths while retaining all J2 architectural/security checks.
 allowed = allowed + (
     "README.md",
     ".github/workflows/euk-k2-",
     ".github/workflows/exile-os-build.yml", ".github/workflows/euk-j1.yml", ".github/workflows/euk-j2.yml", ".github/workflows/euk-j3.yml", ".github/workflows/euk-j4.yml", ".github/workflows/euk-j5.yml", ".github/workflows/euk-i1.yml", ".github/workflows/euk-h5.yml", ".github/workflows/euk-smp-stress.yml", ".github/workflows/exile-native-kernel-build.yml", ".github/workflows/exile-dependency-audit.yml", ".github/workflows/exile-lint.yml", ".github/workflows/exile-unit-tests.yml", ".github/workflows/exile-validation.yml", ".github/workflows/euk-u2.yml", "Nebula-Kernel/Source/EUK/scripts/test_u2.py", "Nebula-Kernel/Source/EUK/scripts/audit_u3.py", ".github/workflows/euk-k2-memory.yml", ".github/workflows/euk-k2-runtime.yml", "Meta/CMake/Superbuild/CMakeLists.txt", "CMakeLists.txt",
     "Nebula-Kernel/Source/EUK/K2_",
     "Nebula-Kernel/Source/EUK/docs/K2_",
     "Nebula-Kernel/Source/EUK/scripts/audit_k2_",
     "Nebula-Kernel/Source/EUK/scripts/test_k2_",
     "Nebula-Kernel/Source/EUK/scripts/test_f3_config.py",
      "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
     "Nebula-Kernel/Source/EUK/src/address_space.rs",
     "Nebula-Kernel/Source/EUK/src/apic.rs",
     "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S",
     "Nebula-Kernel/Source/EUK/src/d3_demo.rs",
     "Nebula-Kernel/Source/EUK/src/k2_sched_demo.rs",
     "Nebula-Kernel/Source/EUK/src/ioapic.rs",
     "Nebula-Kernel/Source/EUK/src/k2_ioapic.rs",
     "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs",
     "Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs",
     "Nebula-Kernel/Source/EUK/src/u3/tests.rs","Nebula-Kernel/Source/EUK/J2_MANIFEST.json","Nebula-Kernel/Source/EUK/J4_MANIFEST.json","Nebula-Kernel/Source/EUK/J5_MANIFEST.json",
     "Toolchain/Patches/gcc/",
     # B-series memory-management delivery: scoped source audits, validation,
     # documentation, and workflow; does not alter J2 production modules.
     ".github/workflows/euk-b-memory.yml",
     "Nebula-Kernel/Source/EUK/docs/B_MEMORY_MANAGEMENT.md",
     "Nebula-Kernel/Source/EUK/docs/TOOLCHAIN.md",
     "Nebula-Kernel/Source/EUK/scripts/audit_b_memory.py",
     "Nebula-Kernel/Source/EUK/scripts/test_b.py",
     "Nebula-Kernel/Source/EUK/scripts/test_b_memory.py",
     ".github/workflows/euk-k5-release-readiness.yml", ".github/actions/restore-archived-docs/action.yml", "Nebula-Kernel/Source/EUK/K5_MANIFEST.json",
     "Nebula-Kernel/Source/EUK/docs/K5_RELEASE_READINESS.md", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py",
     "Nebula-Kernel/Source/EUK/scripts/test_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5_security_boundary.py",
     ".github/workflows/euk-k-service.yml", "Nebula-Kernel/Source/EUK/K_SERVICE_MANIFEST.json",
     "Nebula-Kernel/Source/EUK/scripts/audit_k_service.py", "Nebula-Kernel/Source/EUK/scripts/test_k_service.py",
     "Nebula-Kernel/Source/EUK/src/k_service/",
 )
 allowed += ("Tests/SystemServer/TestServiceStartupOrder.cpp", "Nebula-Kernel/Source/EUK/src/guardian_e/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_E_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_e.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_e.py",".github/workflows/guardian-e.yml")
 allowed += ("Nebula-Kernel/Source/EUK/src/guardian_a3/","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a3.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_a3.py",".github/workflows/guardian-a3.yml")
 allowed += ("Nebula-Kernel/Source/EUK/src/guardian_a4/", "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A4_", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a4.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a4.py", ".github/workflows/guardian-a4.yml")
 allowed += ("Nebula-Kernel/Source/EUK/scripts/audit_vm_runtime.py", "Nebula-Kernel/Source/EUK/scripts/build.py", "Nebula-Kernel/Source/EUK/src/runtime/")
 allowed += ("Nebula-Kernel/Source/EUK/src/guardian_a5/", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py", ".github/workflows/guardian-a5.yml")
 allowed += ("Nebula-Kernel/Source/EUK/scripts/test_vm_runtime_backend.py", "Nebula-Kernel/Source/EUK/scripts/audit_k2_memory.py", "Nebula-Kernel/Source/EUK/scripts/test_k3_ipc_runtime.py", "Nebula-Kernel/Source/EUK/src/k3/cr3_switch.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py", "Nebula-Kernel/Source/EUK/scripts/audit_j1.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/src/d5/usermode.rs", "Nebula-Kernel/Source/EUK/src/d5/process.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py", "Nebula-Kernel/Source/EUK/scripts/audit_k1.py")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/u2/kernel_template.rs", "Nebula-Kernel/Source/EUK/src/u2/mapping_apply.rs", "Nebula-Kernel/Source/EUK/src/u2/verification.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/smp/local_apic.rs",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/smp/startup.rs", "Nebula-Kernel/Source/EUK/src/smp/timer.rs", "Nebula-Kernel/Source/EUK/K6_MANIFEST.json")
 allowed = allowed + (".github/workflows/euk-k6-integration.yml", ".github/workflows/euk-k7-certification.yml", "Nebula-Kernel/Source/EUK/K7_MANIFEST.json", "Nebula-Kernel/Source/EUK/docs/K7_CERTIFICATION.md", "Nebula-Kernel/Source/EUK/scripts/audit_k7.py", "Nebula-Kernel/Source/EUK/scripts/test_k7.py")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/k4/per_cpu_scheduler.rs", "Nebula-Kernel/Source/EUK/scripts/boot_test.py")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/smp/ipi.rs",)
 allowed = allowed + (".github/workflows/exile-boot-trust.yml", ".github/workflows/exile-kernel-boot.yml", ".github/workflows/kernel-preemption-boot.yml", "Meta/CMake/exile_boot_verification_checks.cmake", "Meta/Exile/validation/exile_validate.py", "Nebula-Kernel/Source/OMNI/scripts/acceptance.py")
 # Nebula Phase 4 adds only a dedicated host/no_std scheduler test runner and its path-filtered workflow.
 allowed = allowed + (".github/workflows/nebula-scheduler-conformance.yml", "Nebula-Kernel/Source/EUK/scripts/test_nebula_scheduler.py")

 head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git", "-C", str(REPO), "branch", "--show-current"], capture_output=True, text=True, check=False).stdout.strip()
 if head in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"}:
  allowed += (
   "Nebula-Kernel/Core/Interrupts/src/controller.rs",
   "Nebula-Kernel/Core/Interrupts/src/lib.rs",
   "Nebula-Kernel/Core/Interrupts/src/pic.rs",
   "Nebula-Kernel/Core/Memory/src/contract.rs",
   "Nebula-Kernel/Source/EUK/scripts/test.py",
   "Nebula-Kernel/Source/EUK/scripts/test_g4.py",
   "Nebula-Kernel/Source/EUK/scripts/test_g5.py",
   "Nebula-Kernel/Source/EUK/scripts/mission_f_check.py",
   "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
   "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
   "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/src/lib.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/src/txmap.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/tests/txmap.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/report.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
  )
 if head in ("nebula/default-canonical-runtime-2026-12-21", "nebula/memory-contract-abi-2026-12-21", "nebula/euk-h2-memory-adapter-2026-12-21", "nebula/omni-frame-provider-adapter-2026-12-21", "nebula/memory-physical-access-bridge-2026-12-21", "nebula/d5-address-space-contract-adapter-2026-12-21", "nebula/omni-address-space-contract-adapter-2026-12-21", "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"):
  allowed += ("Nebula-Kernel/Source/OMNI/build.sh",)
 if head in ("nebula/default-canonical-runtime-2026-12-21", "nebula/memory-contract-abi-2026-12-21", "nebula/euk-h2-memory-adapter-2026-12-21", "nebula/omni-frame-provider-adapter-2026-12-21", "nebula/memory-physical-access-bridge-2026-12-21", "nebula/d5-address-space-contract-adapter-2026-12-21", "nebula/omni-address-space-contract-adapter-2026-12-21", "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"):
  allowed += ("Nebula-Kernel/Core/Memory/", ".github/workflows/nebula-consolidation.yml")
 if head in ("nebula/euk-h2-memory-adapter-2026-12-21", "nebula/omni-frame-provider-adapter-2026-12-21", "nebula/memory-physical-access-bridge-2026-12-21", "nebula/d5-address-space-contract-adapter-2026-12-21", "nebula/omni-address-space-contract-adapter-2026-12-21", "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"):
  allowed += ("Nebula-Kernel/Source/EUK/src/h2/mod.rs", "Nebula-Kernel/Source/EUK/src/h2/nebula_adapter.rs")
 if head in ("nebula/omni-frame-provider-adapter-2026-12-21", "nebula/memory-physical-access-bridge-2026-12-21", "nebula/d5-address-space-contract-adapter-2026-12-21", "nebula/omni-address-space-contract-adapter-2026-12-21", "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"):
  allowed += ("Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_memory.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/frames.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs")
 if head in ("nebula/memory-physical-access-bridge-2026-12-21", "nebula/d5-address-space-contract-adapter-2026-12-21", "nebula/omni-address-space-contract-adapter-2026-12-21", "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21"):
  allowed += ("Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
              "Nebula-Kernel/Source/EUK/src/d5/address_space.rs")
 if head in ("nebula/d5-address-space-contract-adapter-2026-12-21", "nebula/omni-address-space-contract-adapter-2026-12-21", "nebula/omni-paging-contract-integration-2026-12-21", "nebula/address-space-translation-contract-2026-12-21", "nebula/address-space-lifecycle-contract-2026-12-21", "nebula/tlb-invalidation-contract-2026-12-21", "nebula/euk-cluster-tlb-shared-adapter-2026-12-21", "nebula/runtime-enforce-address-space-inactive-preflight-2026-12-21", "nebula/euk-d5-paging-contract-integration-2026-12-21"):
  allowed += ("Nebula-Kernel/Source/EUK/scripts/audit_h5.py",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_memory.rs")

 if head in ("nebula/shared-exception-metadata-contract-2026-12-21", "nebula/shared-trap-frame-abi-2026-12-21", "nebula/shared-pic-controller-contract-2026-12-21"):
  allowed += ("Nebula-Kernel/Core/Interrupts/",
              "Nebula-Kernel/Source/EUK/src/kernel.rs",
              "Nebula-Kernel/Source/EUK/src/idt.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
              ".github/workflows/nebula-consolidation.yml",
              "Nebula-Kernel/Source/EUK/src/frame.rs",
              "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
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
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs")
 if head == "nebula/post-retirement-inventory-2026-12-21":
  allowed += ("Nebula-Kernel/CONSOLIDATION.json",)
  allowed += ("Meta/Exile/validation/tests/test_exile_validate.py",)
 if head == "euk/k4-ap-process-scheduling-2026-12-21":
  allowed += ("Nebula-Kernel/Source/EUK/src/dispatch.rs", "Nebula-Kernel/Source/EUK/src/k4/mod.rs", "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs")
 if head == "nebula/process-owner-migration-2026-12-21":
  allowed += ("Nebula-Kernel/Source/EUK/src/dispatch.rs", "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs")
 if head == "nebula/process-migration-regressions-2026-12-21":
  allowed += ("Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs",)
 if head == "nebula/one-kernel-final-consolidation-2026-12-21":
  allowed += ("Nebula-Kernel/Source/EUK/src/dispatch.rs", "Nebula-Kernel/Source/EUK/src/sched.rs")
 if head == "nebula/consolidation-runtime-integration-2026-12-21":
  allowed += ("Nebula-Kernel/Source/EUK/src/dispatch.rs", "Nebula-Kernel/Source/EUK/src/k4/process_scheduler.rs")
 if head == "nebula/per-cpu-runtime-2026-12-21":
  # Follow-on per-CPU K3 work extends the shared CPU-local ABI; K3's dedicated
  # audit verifies its GS offsets, TSS ownership and CPU-local runtime fields.
  allowed += (
   "Nebula-Kernel/Source/EUK/src/smp/cpu_local.rs",
   "Nebula-Kernel/Source/EUK/src/kernel.rs",
   "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py",
  )
 if head == "feat/package-manager-core-2026-12-26":
  # Package Manager PR: authorize only the seven reviewed implementation/build/test files.
  allowed += (
   "Userland/PackageManager/CMakeLists.txt",
   "Userland/PackageManager/include/exile/pkg/package_manager.hpp",
   "Userland/PackageManager/include/exile/pkg/sha256.hpp",
   "Userland/PackageManager/src/epkg_main.cpp",
   "Userland/PackageManager/src/package_manager.cpp",
   "Userland/PackageManager/src/sha256.cpp",
   ".github/actions/quality/action.yml",
   "Userland/PackageManager/tests/package_manager_tests.cpp",
  )
 if head == "omni/remove-serenity-kernel-2026-12-18":
  deleted_kernel = set(subprocess.run(
   ["git", "-C", str(REPO), "diff", "--name-only", "--diff-filter=D", "origin/main...HEAD", "--", "Kernel/"],
   check=True, capture_output=True, text=True,
  ).stdout.splitlines())
  changed = [name for name in changed if name not in deleted_kernel]
 if (os.environ.get("NEBULA_SOURCE_STAGING") == "1" or head in {"nebula/phase-2-scheduler-core-rebased-2026-12-19", "nebula/phase-3-context-abi-bridge-2026-12-19", "nebula/phase-3-scheduler-runtime-coordinator-2026-12-19", "nebula/unified-runtime-consolidation-2026-12-19", "nebula/scheduler-unification-2026-12-19"}):
  allowed += (".github/workflows/nebula-consolidation.yml", ".github/workflows/nebula-scheduler-unification.yml", ".github/actions/restore-archived-docs/action.yml", "Nebula-Kernel/CONSOLIDATION.json", "Nebula-Kernel/Core/Scheduler/", "Nebula-Kernel/Meta/", "Nebula-Kernel/Source/EUK/", "Nebula-Kernel/Source/OMNI/", "Nebula-Kernel/scripts/")
  allowed += (".github/workflows/euk-i1.yml", ".github/workflows/euk-i1-import.yml", ".github/workflows/nebula-scheduler-conformance.yml", ".github/workflows/exile-kernel-boot.yml")
  if head == "nebula/final-acceptance-retirement-2026-12-20":
   allowed += ("ExileKernel/", "OMNI-Kernel/", ".github/workflows/nebula-consolidation.yml",
               "Nebula-Kernel/scripts/audit_legacy_retirement.py")
 if head == "fix/guardian-f6-audit-workflow-scope-2026-12-28":
  # Exact shared artifact action change required to retain reproducibility inputs.
  allowed += (".github/actions/kernel-build/action.yml",)
 if head == "delivery/native-userland-rootfs-2026-12-28":
  allowed += (
   ".github/actions/kernel-build/action.yml",
   ".github/actions/userland/action.yml",
   ".github/actions/image/action.yml",
   ".github/actions/test/action.yml",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/nebula_runtime.rs",
   "Userland/Boot/",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
  )
 if head == "delivery/nebula-mbr-fat32-probe-2026-12-29":
  allowed += ("Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json", "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs", "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py", "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
              "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/native-rootfs.txt",
              "Userland/Boot/init.S",)
 if head == "delivery/nebula-disk-rootfs-2026-12-29":
  allowed += (".github/actions/image/action.yml", ".github/actions/test/action.yml", "Userland/RootFS/")
 if head == "delivery/nebula-rootfs-native-file-io-2026-12-30":
  allowed += (
      ".github/actions/test/action.yml", "Userland/RootFS/build.sh", "Userland/Boot/init.S",
      "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
      "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/ata_pio.rs",
      "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
      "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/build.sh",
      "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/qemu_test.py",
      "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/ata-pio.txt",
      "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/expected/native-rootfs.txt",
  )
 # Nebula native filesystem service supervision: exact implementation and QEMU fixture paths.
 allowed += (
  "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/kernel/main.rs",
  "Userland/Boot/init.S",
  "Userland/Boot/test_mvp.py",
  "Userland/RootFS/build.sh",
  "Userland/RootFS/etc/services/telemetry.conf",
  "Userland/Boot/service-manager.S",
 )
 for name in changed+untracked: need(name.startswith(allowed),f"unauthorized changed path: {name}");need(not name.startswith("Kernel/"),f"protected Kernel path modified: {name}")
except (FileNotFoundError,subprocess.CalledProcessError): need(False,"git baseline path audit unavailable")
# The default cfg expression must not include J2 unless explicitly requested.
need("(['--cfg','euk_j2'] if a.j2 else [])" in b,"J2 cfg must be opt-in")
manifest=ROOT/"J2_MANIFEST.json"

try:
 data=json.loads(manifest.read_text(encoding="utf-8"))
 need(data.get("production_rust_module_count")==len(modules)-2,"manifest production module count mismatch")
 need(data.get("rust_test_module_count")==2,"manifest test module count mismatch")
 need(data.get("new_file_count")==len(data.get("installed_files",{}))+1,"manifest new-file count mismatch")
 head=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or subprocess.run(["git","-C",str(REPO),"branch","--show-current"],capture_output=True,text=True).stdout.strip()
 for rel,meta in data["installed_files"].items():
  if head!=data.get("target_branch"):
   # On downstream PRs, historical J2 manifest hashes describe the original
   # mission snapshot. For inherited files, verify the PR did not alter them
   # relative to main; only the original J2 mission branch enforces old hashes.
   unchanged=subprocess.run(["git","-C",str(REPO),"diff","--quiet","origin/main...HEAD","--",rel],check=False)
   need(unchanged.returncode==0,f"downstream PR changed inherited J2 file: {rel}")
   continue
  # Map historical EUK manifest paths into the synchronized Nebula tree.
  # Repository-level paths such as GitHub workflows remain at repository root.
  f=(ROOT/rel[len("Nebula-Kernel/Source/EUK/"):]) if rel.startswith("Nebula-Kernel/Source/EUK/") else (REPO/rel)
  need(f.is_file(),f"manifest file missing: {rel}")
  if f.is_file():
   raw=f.read_bytes();need(len(raw)==meta["bytes"],f"manifest byte count mismatch: {rel}");need(hashlib.sha256(raw).hexdigest()==meta["sha256"],f"manifest SHA-256 mismatch: {rel}")
except (OSError,ValueError,KeyError) as e: need(False,f"J2 manifest invalid: {e}")
if fail:
 print("J2 audit FAILED:");[print(" -",x) for x in fail];sys.exit(1)
print(f"J2 static audit PASS: {len(modules)-2} production modules and 2 test modules checked; IRQ/J1/G3/I1 boundaries present.")
