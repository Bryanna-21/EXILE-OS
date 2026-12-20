#!/usr/bin/env python3
"""U3 static audit against the reviewed U2/H3 repair baseline."""
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src"
BASE = os.environ.get("EUK_U3_BASE", "55065c08")
REPAIR = os.environ.get("EUK_U2_REPAIR", "55065c08")
REPAIR_PARENT = os.environ.get("EUK_U2_REPAIR_PARENT", "146b6795")
fails = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name +
          ((" :: " + detail) if detail and not ok else ""))
    if not ok:
        fails.append(name)


def git(*args):
    return subprocess.run(
        ["git", *args], cwd=REPO, capture_output=True, text=True
    )


def unchanged(revision, *paths):
    return git("diff", "--quiet", revision, "--", *paths).returncode == 0


check("U3 baseline exists",
      git("cat-file", "-e", BASE + "^{commit}").returncode == 0)
check("U2 repair commit exists",
      git("cat-file", "-e", REPAIR + "^{commit}").returncode == 0)
check("U2 repair parent exists",
      git("cat-file", "-e", REPAIR_PARENT + "^{commit}").returncode == 0)

repair_files = {
    "Nebula-Kernel/Source/EUK/src/u2/mapping_transaction.rs",
    "Nebula-Kernel/Source/EUK/src/u2/mock.rs",
    "Nebula-Kernel/Source/EUK/src/u2/table_allocator.rs",
    "Nebula-Kernel/Source/EUK/src/u2/tests.rs",
}
repair_diff = git(
    "diff", "--name-only", REPAIR_PARENT, REPAIR
).stdout.splitlines()
check("U2 repair commit changes exactly the four reviewed files",
      set(repair_diff) == repair_files,
      str(repair_diff))

branch = (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")
          or git("branch", "--show-current").stdout.strip())
k2_branch = "delivery/euk-k2-final-validation-2026-12-12"
u3_branch = "euk/mission-u3-guarded-kernel-stacks"
u3_repair_branch = "repair/euk-u3-h3-integration-2026-12-07"
phase1_branch = branch in ("delivery/euk-phase1-vm-runtime-2026-12-13", "feat/euk-phase1-production-backend-2026-12-13")
successor_branch = branch in (
    "main", k2_branch, u3_repair_branch, "fix/ci-u3-audit-successor-scope"
) or phase1_branch
unrelated_branch = not successor_branch and branch != u3_branch
protected_boot = ("Kernel", "Nebula-Kernel/Source/EUK/src/uefi_boot.rs")
if branch == u3_branch:
    check("protected legacy Kernel and UEFI boot sources unchanged since U3 baseline",
          unchanged(BASE, *protected_boot))
else:
    print("SKIP historical legacy Kernel comparison outside the U3 delivery branch: " + branch)
if branch == u3_branch:
    protected_predecessors = (
        "Nebula-Kernel/Source/EUK/src/frame_alloc.rs",
        "Nebula-Kernel/Source/EUK/src/h2",
        "Nebula-Kernel/Source/EUK/src/e3",
        "Nebula-Kernel/Source/EUK/src/e4",
        "Nebula-Kernel/Source/EUK/src/arch/x86_64",
    )
    check("H1/H2/E3/E4 and architecture sources unchanged since U3 baseline",
          unchanged(BASE, *protected_predecessors))
else:
    print("SKIP historical predecessor-isolation comparison outside the U3 delivery branch: " + branch)

adapter_path = "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs"
stack_path = "Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs"
u2_changed = set(git("diff", "--name-only", BASE, "--",
                     "Nebula-Kernel/Source/EUK/src/u2").stdout.splitlines())
u3_changed = set(git("diff", "--name-only", BASE, "--",
                     "Nebula-Kernel/Source/EUK/src/u3").stdout.splitlines())

if unrelated_branch:
    print("SKIP historical U2/U3 delivery-diff inventory on unrelated branch " + branch)
elif branch == u3_branch:
    check("U2 changes are limited to boot_adapter.rs",
          u2_changed == {adapter_path}, str(u2_changed))
else:
    successor_u2_paths = {
        adapter_path,
        "Nebula-Kernel/Source/EUK/src/u2/kernel_template.rs",
        "Nebula-Kernel/Source/EUK/src/u2/verification.rs",
        "Nebula-Kernel/Source/EUK/src/u2/mapping_apply.rs",
    }
    check("U2 successor changes stay within reviewed U2 modules",
          u2_changed <= successor_u2_paths and adapter_path in u2_changed,
          str(u2_changed))
    if phase1_branch:
        check("Phase 1 overlay leaves U3 implementation unchanged",
              not u3_changed, str(u3_changed))
    elif successor_branch:
        successor_u3_paths = {
            "Nebula-Kernel/Source/EUK/src/u3/geometry.rs",
            "Nebula-Kernel/Source/EUK/src/u3/hw.rs",
            "Nebula-Kernel/Source/EUK/src/u3/mod.rs",
            "Nebula-Kernel/Source/EUK/src/u3/pt.rs",
            "Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs",
            "Nebula-Kernel/Source/EUK/src/u3/tests.rs",
        }
        check("U3 successor changes stay within reviewed U3 modules",
              u3_changed <= successor_u3_paths and stack_path in u3_changed,
              str(u3_changed))
    else:
        check("U3 changes are limited to stack_vm.rs",
              u3_changed == {stack_path}, str(u3_changed))

adapter_source = (REPO / adapter_path).read_text(encoding="utf-8")
stack_source = (REPO / stack_path).read_text(encoding="utf-8")

for signature in (
    "pub fn allocate_owned(",
    "pub fn release_owned(",
    "pub fn owner_of(",
    "pub fn audit_ownership(",
    "pub fn ownership_stats(",
):
    check("KernelFrames exposes " + signature,
          signature in adapter_source)

check("KernelFrames does not expose raw memory_mut",
      "pub fn memory_mut" not in adapter_source)

check("U3 uses only the narrow KernelFrames ownership API",
      "memory_mut()" not in stack_source
      and "allocate_owned(" in stack_source
      and stack_source.count("release_owned(") == 2
      and "owner_of(" in stack_source
      and "audit_ownership()" in stack_source
      and "ownership_stats()" in stack_source)

check("no Cargo.toml in ExileKernel",
      not any(ROOT.rglob("Cargo.toml")))

u3 = ROOT / "src" / "u3"
files = {f.name: f.read_text(encoding="utf-8")
         for f in sorted(u3.glob("*.rs"))}
required = {
    "mod.rs", "geometry.rs", "pt.rs",
    "stack_vm.rs", "hw.rs", "tests.rs"
}
check("U3 production and test modules present",
      required <= set(files))
check("no empty or stub U3 files",
      all(len(t) > 400 for t in files.values()))

prod = {n: t for n, t in files.items() if n != "tests.rs"}
for pattern, label in (
    (r"\b(unimplemented|todo)!|\bTODO\b|\bFIXME\b", "placeholders"),
    (r"\bstatic\s+mut\b", "static mut"),
    (r"\bFrameToken\b|\ballocate_aligned\b|\balloc_pages\b|\bFrameAllocator\b",
     "direct H1 allocator access"),
    (r"\bunwrap\(\)|\bexpect\(", "production unwrap/expect"),
):
    bad = [n for n, source in prod.items()
           if re.search(pattern, re.sub(r"//.*", "", source))]
    check("no " + label + " in U3 production modules", not bad, str(bad))

bad_unsafe = []
for name, source in prod.items():
    lines = source.splitlines()
    for index, line in enumerate(lines):
        if re.search(r"\bunsafe\s*(\{|fn)", line):
            context = "\n".join(lines[max(0, index - 8):index + 1])
            if "SAFETY" not in context and "# Safety" not in context:
                bad_unsafe.append(f"{name}:{index + 1}")
check("unsafe blocks/functions have safety documentation",
      not bad_unsafe, str(bad_unsafe))

stack = files.get("stack_vm.rs", "")
check("page-table and stack ownership use U2/H2",
      "TableFrames" in stack and "FrameOwner::Kernel" in stack)
check("guard page excluded from stack mapping",
      "map_page(txn, root, base + i * PAGE" in stack
      and "guard" in stack.lower())
check("stack mappings use supervisor RW+NX permissions",
      "PERMS_DATA" in stack
      and not re.search(r"PERMS_TEXT|user:\s*true", stack))
check("single-CPU limitation documented",
      "single CPU" in files.get("mod.rs", "").lower()
      or "no shootdown" in files.get("mod.rs", "").lower())

# The rollback-failure paths must quarantine rather than release possibly
# referenced page-table or stack frames.
check("create rollback failure has quarantine coverage",
      "create_rollback_failure_quarantines_slot_and_retains_h2_lease"
      in files.get("tests.rs", ""))
check("destroy rollback failure has quarantine coverage",
      "destroy_rollback_failure_consumes_handle_and_quarantines_lease"
      in files.get("tests.rs", ""))
check("quarantine state is represented in production code",
      "Quarantined" in stack and "TableCorrupt" in stack)

tests = files.get("tests.rs", "")
check("at least 19 U3 host tests with rollback/stale/audit cases",
      len(re.findall(r"#\[test\]", tests)) >= 19
      and all(token in tests for token in
              ("rolls_back", "stale", "audit_detects",
               "create_rollback_failure", "destroy_rollback_failure")))

# Opt-in build integration and live high-half boot hook.
build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
kernel = (SRC / "kernel.rs").read_text(encoding="utf-8")

check("build exposes opt-in U3 and overflow fault flags",
      "--u3" in build and "u3_overflow" in build)
check("U3 build requires high-half mode",
      "if a.u3 and not a.high_half:" in build
      and "'--u3 requires --high-half'" in build)
check("U3 overflow fault requires U3",
      "if a.hh_fault == 'u3_overflow' and not a.u3:" in build
      and "'--hh-fault u3_overflow requires --u3'" in build)
check("U3 cfg is emitted only when requested",
      ("['--cfg','euk_u3'] if a.u3 else []" in build
       or "['--cfg','euk_u3'] if (a.u3 or a.u4) else []" in build))

module_gate = re.search(
    r"#\[cfg\(euk_u3\)\]\s*#\[allow\(dead_code\)\]\s*mod u3;",
    kernel
)
hook = kernel.find("super::u3_run(&mut adapter, outcome.root);")
u2_probe = kernel.find('serial("EUK: U2 probes ok')
fault_probe = kernel.find("fault_probe();", hook if hook >= 0 else 0)
check("kernel U3 module is cfg-gated", module_gate is not None)
check("U3 runner is called after U2 probes and before fault probe",
      u2_probe >= 0 and hook > u2_probe and fault_probe > hook)
check("U3 runner and overflow probe are cfg-gated",
      "#[cfg(euk_u3)]" in kernel
      and "#[cfg(all(euk_u3, euk_hh_fault_u3_overflow))]" in kernel
      and "fn u3_run" in kernel
      and "fn u3_overflow" in kernel)
check("U3 runtime success marker is present",
      "EUK: U3 selftest ok" in kernel)
print("U3 audit FAIL: " + ", ".join(fails) if fails
      else "U3 audit PASS (source and baseline checks only)")
sys.exit(1 if fails else 0)
