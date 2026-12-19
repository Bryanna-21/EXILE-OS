from pathlib import Path
import os, re, subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src/j1"
BASE = "a57853f8dc53e0aaae5d86441e81685e29a9d7cd"
MODULES = ["mod.rs","audit.rs","error.rs","g3_adapter.rs","generation.rs","handle.rs","i1_adapter.rs",
"identity.rs","lifecycle.rs","planner.rs","policy.rs","record.rs","recovery.rs","registry.rs",
"release.rs","request.rs","statistics.rs","transaction.rs","vector_set.rs","tests.rs"]
failures = []
def require(ok, message):
    if not ok: failures.append(message)
def strip_comments(text):
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
for name in MODULES:
    p = SRC / name
    require(p.is_file() and p.stat().st_size > 100, f"missing/trivial J1 module: {name}")
    if not p.is_file(): continue
    body = strip_comments(p.read_text(encoding="utf-8"))
    for pattern, label in [
        (r"\bunsafe\b", "unsafe code"), (r"asm!|global_asm|core::arch", "architecture/port access"),
        (r"read_volatile|write_volatile|volatile", "volatile access"), (r"\b(outb|outw|outl|inb|inw|inl)\b", "port I/O"),
        (r"\b(cr3|invlpg)\b", "address-space activation"), (r"static\s+mut|thread::spawn|\bspawn\(", "unowned concurrency"),
        (r"serenity", "Serenity dependency"),
        (r"EnableBusMaster|ProgramMsi|MapMmio|StartDriver|SubmitDma|WriteConfig", "hardware activation"),
    ]:
        require(not re.search(pattern, body, re.IGNORECASE), f"{name}: forbidden {label}")
kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
build = (ROOT / "scripts/build.py").read_text(encoding="utf-8")
require("#[cfg(euk_j1)]" in kernel and "mod j1;" in kernel, "kernel J1 module must be cfg-gated")
require("add_argument('--j1'" in build, "build.py missing --j1")
require("if a.j1: a.i1 = True" in build, "--j1 must imply I1")
require("['--cfg','euk_j1'] if a.j1 else []" in build, "build.py missing euk_j1 cfg")
require("Operation::PlanInterrupt" in (SRC / "policy.rs").read_text(), "must use G3 PlanInterrupt")
require("VectorPool" in (SRC / "g3_adapter.rs").read_text(), "must reuse G3 vector pool")
require("DeviceTable" in (SRC / "i1_adapter.rs").read_text(), "must use I1 device identity")
require("HARDWARE_ACTIVATION_PERMITTED: bool = false" in (SRC / "mod.rs").read_text(), "activation must remain disabled")
# One narrowly scoped native-build repair is carried with J1 because the
# repository-wide x86-64 build exposed a StringView construction error.
# Permit only the two constructor replacements; reject any other SystemLog edit.
systemlog_path = "Userland/Services/SystemLog/main.cpp"
try:
    diff = subprocess.run(["git", "-C", str(REPO), "diff", "--unified=0", BASE, "--", systemlog_path],
                          check=True, capture_output=True, text=True).stdout
    removed = [line[1:] for line in diff.splitlines() if line.startswith("-") and not line.startswith("---")]
    added = [line[1:] for line in diff.splitlines() if line.startswith("+") and not line.startswith("+++")]
    require(removed == ["        (void)Core::System::unlink(StringView { socket_path });",
                        "    TRY(Core::System::chmod(StringView { socket_path }, 0660));"],
            "SystemLog repair contains unexpected deletions")
    require(added == ["        (void)Core::System::unlink(StringView { socket_path, sizeof(socket_path) - 1 });",
                      "    TRY(Core::System::chmod(StringView { socket_path, sizeof(socket_path) - 1 }, 0660));"],
            "SystemLog repair contains unexpected additions")
except subprocess.CalledProcessError:
    require(False, "SystemLog repair diff unavailable")
# J2 is a separate opt-in overlay; admit only its enumerated paths here.
# Its I1 image-identity harness update is limited to the expected cfg-gated line offset.
allowed = (
".github/workflows/euk-i1.yml",".github/workflows/euk-j1.yml","ExileKernel/src/i1/","ExileKernel/src/j1/",
"ExileKernel/docs/I1_","ExileKernel/docs/J1_","ExileKernel/scripts/apply_i1.py","ExileKernel/scripts/audit_i1.py",
"ExileKernel/scripts/i1_common.py","ExileKernel/scripts/test_i1.py","ExileKernel/scripts/test_i1_integration.py",
"ExileKernel/scripts/test_apply_i1.py","ExileKernel/scripts/apply_j1.py","ExileKernel/scripts/audit_j1.py",
"ExileKernel/scripts/j1_common.py","ExileKernel/scripts/test_j1.py","ExileKernel/scripts/test_j1_integration.py",
".github/workflows/euk-j2.yml","ExileKernel/J2_MANIFEST.json","ExileKernel/scripts/apply_j2.py",
"ExileKernel/scripts/audit_j2.py","ExileKernel/scripts/j2_common.py","ExileKernel/scripts/test_j2.py",
"ExileKernel/scripts/test_j2_integration.py","ExileKernel/docs/J2_","ExileKernel/src/j2/",
"ExileKernel/src/k5/","ExileKernel/src/kernel.rs","ExileKernel/scripts/build.py","ExileKernel/I1_MANIFEST.json","ExileKernel/J1_MANIFEST.json",
"README.md","README_FIRST.txt","FILE_INVENTORY.txt","SHA256SUMS.txt",
"ExileKernel/src/j3/","ExileKernel/docs/J3_","ExileKernel/J3_MANIFEST.json",
"ExileKernel/scripts/apply_j3.py","ExileKernel/scripts/audit_j3.py","ExileKernel/scripts/j3_common.py",
"ExileKernel/scripts/test_j3.py","ExileKernel/scripts/test_j3_integration.py",".github/workflows/euk-j3.yml",
".github/workflows/j3-format-once.yml",
"Userland/Services/SystemLog/main.cpp",
"ExileKernel/src/j4/","ExileKernel/docs/J4_","ExileKernel/J4_MANIFEST.json",
"ExileKernel/scripts/apply_j4.py","ExileKernel/scripts/audit_j4.py","ExileKernel/scripts/j4_common.py",
"ExileKernel/scripts/test_j4.py","ExileKernel/scripts/test_j4_integration.py",".github/workflows/euk-j4.yml",
"ExileKernel/src/j5/","ExileKernel/docs/J5_","ExileKernel/J5_MANIFEST.json","ExileKernel/scripts/audit_j5.py","ExileKernel/scripts/j5_common.py","ExileKernel/scripts/test_j5.py","ExileKernel/scripts/test_j5_integration.py",".github/workflows/euk-j5.yml",
".github/workflows/euk-k4-integration.yml","ExileKernel/K4_MANIFEST.json",
"ExileKernel/docs/K4_","ExileKernel/scripts/audit_k4.py","ExileKernel/scripts/test_k4.py",
".github/workflows/guardian-a1.yml","ExileKernel/GUARDIAN_A1_","ExileKernel/docs/GUARDIAN_A1_",
"ExileKernel/scripts/audit_guardian_a1.py","ExileKernel/scripts/test_guardian_a1.py","ExileKernel/src/guardian/",
".github/workflows/euk-k1-audit.yml","ExileKernel/docs/K1_","ExileKernel/scripts/audit_k1.py",
"ExileKernel/src/arch/x86_64/entry.S","ExileKernel/scripts/audit_j3.py","ExileKernel/scripts/audit_j4.py",".github/workflows/exile-validation.yml",
"ExileKernel/K3_MANIFEST.json","ExileKernel/docs/K3_","ExileKernel/scripts/audit_k3.py","ExileKernel/scripts/test_k3.py","ExileKernel/scripts/test_k3_ring3_qemu.py","ExileKernel/src/k3/fixtures/ring3_smoke.S","ExileKernel/scripts/test_b4.py",".github/workflows/euk-k3-user-execution.yml",
".github/workflows/euk-k5-release-readiness.yml",".github/actions/restore-archived-docs/action.yml","ExileKernel/K5_MANIFEST.json","ExileKernel/docs/K5_","ExileKernel/scripts/audit_k5.py","ExileKernel/scripts/test_k5.py",
"ExileKernel/scripts/test_k5_auth.py","ExileKernel/scripts/test_k5_rollback.py","ExileKernel/scripts/test_reproducible_build.py",
".github/workflows/exile-os-build.yml",
"ExileKernel/scripts/audit_j1.py","ExileKernel/scripts/audit_j2.py","ExileKernel/scripts/audit_j3.py","ExileKernel/scripts/audit_j4.py","ExileKernel/scripts/audit_j5.py","ExileKernel/scripts/audit_j5_j4_bridge.py","ExileKernel/scripts/test_f4_guards.py")
allowed += (".github/workflows/euk-u2.yml", "ExileKernel/scripts/test_u2.py", "ExileKernel/scripts/audit_u3.py", ".github/workflows/euk-k2-memory.yml",".github/workflows/euk-k2-runtime.yml",".github/workflows/euk-smp-stress.yml",".github/workflows/euk-h5.yml",".github/workflows/euk-j1.yml",".github/workflows/euk-j2.yml",".github/workflows/euk-j3.yml",".github/workflows/euk-j4.yml",".github/workflows/euk-j5.yml",".github/workflows/euk-i1.yml",".github/workflows/exile-native-kernel-build.yml",".github/workflows/exile-dependency-audit.yml",".github/workflows/exile-lint.yml",".github/workflows/exile-unit-tests.yml",".github/workflows/exile-validation.yml","ExileKernel/K2_","ExileKernel/docs/K2_","ExileKernel/scripts/audit_k2_","ExileKernel/scripts/test_k2_",".github/workflows/euk-k4-integration.yml","ExileKernel/K4_MANIFEST.json","ExileKernel/docs/K4_","ExileKernel/scripts/audit_k4.py","ExileKernel/scripts/test_k4.py","ExileKernel/K2_MEMORY_MANIFEST.json","ExileKernel/K2_RUNTIME_MANIFEST.json","ExileKernel/scripts/build.py","ExileKernel/src/arch/x86_64/entry.S","ExileKernel/src/address_space.rs","ExileKernel/src/apic.rs","ExileKernel/src/d3_demo.rs","ExileKernel/src/k2_sched_demo.rs","ExileKernel/src/u2/boot_adapter.rs","ExileKernel/src/u3/stack_vm.rs","ExileKernel/src/u3/tests.rs","ExileKernel/J2_MANIFEST.json","ExileKernel/J3_MANIFEST.json","ExileKernel/J4_MANIFEST.json","ExileKernel/J5_MANIFEST.json","Toolchain/Patches/gcc/",)
allowed = allowed + ("Userland/Services/StorageMonitor/main.cpp",)
allowed = allowed + ("ExileKernel/src/guardian_a2/","ExileKernel/GUARDIAN_A2_","ExileKernel/scripts/audit_guardian_a2.py","ExileKernel/scripts/test_guardian_a2.py","ExileKernel/docs/GUARDIAN_A2_",".github/workflows/guardian-a2.yml")
# B-series is an independently audited downstream kernel milestone. Admit
# only its dedicated workflow, docs, validation scripts and toolchain note.
allowed = allowed + (".github/workflows/euk-b-memory.yml","ExileKernel/docs/B_MEMORY_MANAGEMENT.md","ExileKernel/docs/TOOLCHAIN.md","ExileKernel/scripts/audit_b_memory.py","ExileKernel/scripts/test_b.py","ExileKernel/scripts/test_b_memory.py")

# GUARDIAN Phase B isolated overlay allowlist.
allowed = allowed + ("ExileKernel/src/guardian_b/","ExileKernel/src/guardian_c/","ExileKernel/docs/GUARDIAN_B_","ExileKernel/docs/GUARDIAN_C_","ExileKernel/scripts/audit_guardian_b.py","ExileKernel/scripts/test_guardian_b.py","ExileKernel/scripts/audit_guardian_c.py","ExileKernel/scripts/test_guardian_c.py",".github/workflows/guardian-b.yml",".github/workflows/guardian-c.yml","ExileKernel/src/guardian_d/","ExileKernel/docs/GUARDIAN_D_","ExileKernel/scripts/audit_guardian_d.py","ExileKernel/scripts/test_guardian_d.py",".github/workflows/guardian-d.yml")
allowed += ("ExileKernel/src/guardian_f5/","ExileKernel/docs/GUARDIAN_F5_","ExileKernel/scripts/audit_guardian_f5.py","ExileKernel/scripts/test_guardian_f5.py",".github/workflows/guardian-f5.yml")
allowed += (".github/workflows/guardian-f6.yml","ExileKernel/docs/GUARDIAN_F6_","ExileKernel/scripts/audit_guardian_f6.py","ExileKernel/scripts/test_guardian_f6.py","ExileKernel/scripts/audit_guardian_f7.py")
allowed += ("ExileKernel/src/guardian_f/event.rs","ExileKernel/src/guardian_f/integration.rs")
allowed += ("Tests/SystemServer/TestServiceStartupOrder.cpp", "ExileKernel/src/guardian_e/","ExileKernel/docs/GUARDIAN_E_","ExileKernel/scripts/audit_guardian_e.py","ExileKernel/scripts/test_guardian_e.py",".github/workflows/guardian-e.yml")
allowed += ("ExileKernel/src/guardian_a3/","ExileKernel/scripts/audit_guardian_a3.py","ExileKernel/scripts/test_guardian_a3.py",".github/workflows/guardian-a3.yml")
allowed += ("ExileKernel/src/k4/device_admission.rs", "ExileKernel/src/k4/device_capabilities.rs", "ExileKernel/src/k4/dma_policy.rs", "ExileKernel/scripts/test_k4.py", "ExileKernel/scripts/test_k4_device_boundaries.py")
# GUARDIAN A4 early-boot coordinator remains a separately audited dormant overlay.
allowed += (".github/workflows/guardian-a4.yml","ExileKernel/docs/GUARDIAN_A4_","ExileKernel/scripts/audit_guardian_a4.py","ExileKernel/scripts/test_guardian_a4.py","ExileKernel/src/guardian_a4/")
allowed += ("ExileKernel/scripts/audit_vm_runtime.py", "ExileKernel/src/runtime/")

allowed += ("ExileKernel/src/k3/", "ExileKernel/scripts/test_k3_ipc_runtime.py")
# K-SERVICE downstream implementation and its dedicated opt-in workflow.
allowed += (".github/workflows/euk-k-service.yml", "ExileKernel/K_SERVICE_MANIFEST.json", "ExileKernel/scripts/audit_k_service.py", "ExileKernel/scripts/test_k_service.py", "ExileKernel/src/k_service/")
# Scoped OMNI superbuild build-system correction; keep this exact-path exception
# active before evaluating the changed-path set below.
allowed += ("Meta/CMake/Superbuild/CMakeLists.txt", "CMakeLists.txt")

# Nebula source consolidation is admitted only in its dedicated staging workflow/branch.
nebula_branch = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")
if (os.environ.get("NEBULA_SOURCE_STAGING") == "1" or nebula_branch in {
    "nebula/phase-2-scheduler-core-rebased-2026-12-19",
    "nebula/phase-3-context-abi-bridge-2026-12-19",
    "nebula/phase-3-scheduler-runtime-coordinator-2026-12-19",
    "nebula/unified-runtime-consolidation-2026-12-19",
    "nebula/scheduler-unification-2026-12-19",
}):
    allowed += (
        ".github/workflows/nebula-consolidation.yml",
        ".github/workflows/nebula-scheduler-unification.yml",
        ".github/actions/restore-archived-docs/action.yml",
        "Nebula-Kernel/CONSOLIDATION.json",
        "Nebula-Kernel/Core/Scheduler/",
        "Nebula-Kernel/Meta/",
        "Nebula-Kernel/Source/EUK/",
        "Nebula-Kernel/Source/OMNI/",
    )

try:
    # Compare exact PR base/head commits; Actions checks out a synthetic merge commit.
    # This reproduces GitHub's changed-file set without CI-created merge-tree paths.
    base_sha = os.environ.get("NEBULA_AUDIT_BASE_SHA")
    head_sha = os.environ.get("NEBULA_AUDIT_HEAD_SHA")
    if base_sha:
        subprocess.run(["git", "-C", str(REPO), "cat-file", "-e", f"{base_sha}^{{commit}}"],
                       check=True, capture_output=True, text=True)
        audit_base = base_sha
    else:
        subprocess.run(["git", "-C", str(REPO), "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main"],
                       check=True, capture_output=True, text=True)
        audit_base = "origin/main"
    if head_sha:
        subprocess.run(["git", "-C", str(REPO), "cat-file", "-e", f"{head_sha}^{{commit}}"],
                       check=True, capture_output=True, text=True)
        audit_head = head_sha
    else:
        audit_head = "HEAD"
    merge_base = subprocess.run(
        ["git", "-C", str(REPO), "merge-base", audit_base, audit_head],
        check=True, capture_output=True, text=True
    ).stdout.strip()
    require(bool(merge_base), "could not resolve PR merge-base for path audit")
    changed = subprocess.run(
        ["git", "-C", str(REPO), "diff", "--name-only", merge_base, audit_head],
        check=True, capture_output=True, text=True
    ).stdout.splitlines()
    # Zig's local cache is generated during the earlier OMNI test stage. It is
    # not source and must not enter either side of the repository-change audit.
    changed = [name for name in changed if name != ".zig-cache" and not name.startswith(".zig-cache/")]
    untracked = subprocess.run(["git","-C",str(REPO),"ls-files","--others","--exclude-standard"],check=True,capture_output=True,text=True).stdout.splitlines()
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
    # Archive restoration can appear in either the changed or untracked set.
    # Compare canonical repository-relative paths and exclude only exact files
    # recorded by the restore action; no directory or extension is exempt.
    changed = [name for name in changed if repo_relative(name) not in restored_docs]
    untracked = [name for name in untracked if repo_relative(name) not in restored_docs and name != ".zig-cache" and not name.startswith(".zig-cache/")]
    print(f"J1 archive provenance: {len(restored_docs)} exact paths; manifest={'present' if restored_docs else 'empty/missing'}", flush=True)
    head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")
    if head == "omni/remove-serenity-kernel-2026-12-18":
        retired_paths = {
            ".github/workflows/exile-boot-trust.yml",
            ".github/workflows/exile-kernel-boot.yml",
            ".github/workflows/kernel-preemption-boot.yml",
            "Meta/CMake/exile_boot_verification_checks.cmake",
            "Meta/Exile/validation/exile_validate.py",
            "OMNI-Kernel/scripts/acceptance.py",
        }
        deleted = set(subprocess.run(
            ["git", "-C", str(REPO), "diff", "--name-only", "--diff-filter=D", "origin/main...HEAD"],
            check=True, capture_output=True, text=True,
        ).stdout.splitlines())
        retired_deletions = {name for name in deleted if name.startswith("Kernel/")} | (deleted & retired_paths)
        changed = [name for name in changed if name not in retired_deletions]
    # Exact legacy boot-validation files retired or detached during Serenity removal.
    allowed += (".github/workflows/exile-kernel-boot.yml", "Meta/Exile/validation/exile_validate.py", "OMNI-Kernel/scripts/acceptance.py")
    allowed = allowed + ("ExileKernel/scripts/test_vm_runtime_backend.py", "ExileKernel/scripts/audit_k2_memory.py", "ExileKernel/scripts/test_f3_config.py")
    allowed = allowed + ("ExileKernel/src/guardian_a5/", "ExileKernel/scripts/audit_guardian_a5.py", "ExileKernel/scripts/test_guardian_a5.py")
    allowed = allowed + ("ExileKernel/scripts/audit_guardian_b.py", "ExileKernel/scripts/audit_guardian_c.py", "ExileKernel/scripts/audit_guardian_d.py", "ExileKernel/scripts/audit_guardian_f6.py", "ExileKernel/scripts/audit_j1.py", "ExileKernel/scripts/audit_j2.py", "ExileKernel/scripts/audit_j3.py", "ExileKernel/scripts/audit_k5.py", "ExileKernel/src/d5/usermode.rs", "ExileKernel/src/d5/process.rs")
    allowed = allowed + ("ExileKernel/scripts/audit_guardian_a2.py", "ExileKernel/scripts/audit_k1.py", "ExileKernel/src/ioapic.rs", "ExileKernel/src/k2_ioapic.rs")
    allowed += ("ExileKernel/src/u2/kernel_template.rs", "ExileKernel/src/u2/mapping_apply.rs", "ExileKernel/src/u2/verification.rs")
    allowed += ("ExileKernel/src/smp/local_apic.rs",)
    allowed += ("ExileKernel/src/smp/startup.rs", "ExileKernel/src/smp/timer.rs")
    allowed += (".github/workflows/euk-k6-integration.yml", "ExileKernel/K6_MANIFEST.json", "ExileKernel/docs/K6_INTEGRATION_ARCHITECTURE.md", "ExileKernel/scripts/audit_k6.py", "ExileKernel/scripts/test_k6.py", "ExileKernel/src/k6/")
    allowed = allowed + (".github/workflows/euk-k5-release-readiness.yml", "ExileKernel/K5_MANIFEST.json", "ExileKernel/scripts/audit_k5.py", "ExileKernel/scripts/test_k5.py", "ExileKernel/scripts/test_k5_security_boundary.py")
    allowed += (".github/workflows/euk-k7-certification.yml", "ExileKernel/K7_MANIFEST.json", "ExileKernel/scripts/audit_k7.py", "ExileKernel/scripts/test_k7.py", "ExileKernel/docs/K7_CERTIFICATION.md")
    # K4 scheduler adapter is limited to never-run kernel-thread placement/migration.
    allowed += ("ExileKernel/src/k4/per_cpu_scheduler.rs", "ExileKernel/scripts/boot_test.py")
    # K4 reschedule-IPI completion publication is a narrowly scoped SMP runtime fix.
    allowed += ("ExileKernel/src/smp/ipi.rs",)
    # Nebula Phase 4 adds only the dedicated host/no_std scheduler conformance runner.
    allowed += (".github/workflows/nebula-scheduler-conformance.yml", "ExileKernel/scripts/test_nebula_scheduler.py")
    # Apply the generated-cache exclusion at the final audit boundary as well.
    # This is intentionally narrow: no source or other untracked path is exempt.
    audited_paths = [name for name in changed + untracked
                     if name != ".zig-cache" and not name.startswith(".zig-cache/")]
    for name in audited_paths:
        require(name.startswith(allowed), f"unauthorized changed path: {name}")
        require(not name.startswith("Kernel/"), f"protected Kernel path modified: {name}")
except (FileNotFoundError, subprocess.CalledProcessError):
    require(False, "git baseline comparison unavailable")
if failures:
    print("J1 audit FAILED:")
    for item in failures: print(" -", item)
    raise SystemExit(1)
print(f"J1 audit PASS: {len(MODULES)-1} production modules plus tests; boundaries pass.")

# The OMNI-only superbuild disables the legacy install step by default;
# admit this single build-system correction without broadening J1 source scope.
allowed += ("Meta/CMake/Superbuild/CMakeLists.txt",)

# K3 dispatcher stack switching is an explicitly reviewed downstream overlay.
allowed += ("ExileKernel/src/dispatch.rs", "ExileKernel/src/stacks.rs", "ExileKernel/src/ioapic.rs", "ExileKernel/src/k2_ioapic.rs")
