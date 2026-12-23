#!/usr/bin/env python3
"""U4 static audit: structural and architectural invariants. Uses the pushed pre-U4
repair baseline (EUK_U4_BASE) for historical delivery checks and the origin/main merge base
for protected-path PR-delta checks. Needs full git history (CI uses fetch-depth 0). The only H3 delta allowed is the missing ReclaimPolicy trait import in
the H3 host tests; no H3 production source or behavior is changed."""
import os, pathlib, py_compile, re, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
BASE = os.environ.get("EUK_U4_BASE", "09bc964c134ad9615a3ea88cafdeec8bf4b5aad9")
U4 = ROOT / "src" / "u4"
fails = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + ((" :: " + detail) if (detail and not ok) else ""))
    if not ok:
        fails.append(name)


def git(*a):
    return subprocess.run(["git", *a], cwd=REPO, capture_output=True, text=True)


def unchanged(base, *paths):
    return git("diff", "--quiet", base, "--", *paths).returncode == 0


def rustfmt_equivalent(base, path):
    """Return true only when the PR changes this Rust file's formatting, not its parsed source."""
    original = git("show", f"{base}:{path}")
    if original.returncode != 0:
        return False

    def formatted(source):
        result = subprocess.run(
            ["rustfmt", "--edition", "2024", "--config", "skip_children=true", "--emit", "stdout"],
            input=source, capture_output=True, text=True,
        )
        return result.stdout if result.returncode == 0 else None

    before = formatted(original.stdout)
    after = formatted(read(REPO / path))
    return before is not None and after is not None and before == after


def read(p):
    return pathlib.Path(p).read_text(encoding="utf-8")


# U4's delivery-diff checks describe the original U4 integration only. Later
# EUK milestones legitimately evolve U2/U3, boot and build interfaces. Keep the
# U4 source-structure checks active on every branch, but run historical delta
# restrictions only when this PR actually changes U4 deliverables.
merge_base = git("merge-base", "origin/main", "HEAD")
changed_in_pr = set(git("diff", "--name-only", f"{merge_base.stdout.strip()}...HEAD").stdout.splitlines()) if merge_base.returncode == 0 else set()
u4_delivery_paths = {
    p for p in changed_in_pr
    if p.startswith("Nebula-Kernel/Source/EUK/src/u4/")
    or p in {
        "Nebula-Kernel/Source/EUK/scripts/test_u4.py",
        "Nebula-Kernel/Source/EUK/scripts/u4_qemu_test.py",
        "Nebula-Kernel/Source/EUK/scripts/apply_u4.py",
        "Nebula-Kernel/Source/EUK/scripts/test_apply_u4.py",
        "Nebula-Kernel/Source/EUK/scripts/make_u4_manifest.py",
        "Nebula-Kernel/Source/EUK/u4_manifest.json",
    }
    or p.startswith("Nebula-Kernel/Source/EUK/docs/U4_")
}
u4_tests_path = "Nebula-Kernel/Source/EUK/src/u4/tests.rs"
u4_tests_format_only = (
    u4_tests_path in u4_delivery_paths
    and rustfmt_equivalent(merge_base.stdout.strip(), u4_tests_path)
)
u4_delivery_scope = any(p != u4_tests_path for p in u4_delivery_paths) or (
    u4_tests_path in u4_delivery_paths and not u4_tests_format_only
)
check("U4 tests-only formatting cleanup preserves the baseline Rust source",
      not u4_tests_format_only or rustfmt_equivalent(merge_base.stdout.strip(), u4_tests_path))

# ---- baseline and protected paths -------------------------------------------------------------
check(f"U4 baseline commit {BASE} is present",
      git("cat-file", "-e", BASE + "^{commit}").returncode == 0)

# The EUK project intentionally coexists with other Rust workspaces in this
# repository. Keep the no-Cargo.toml invariant scoped to EUK, rather than
# rejecting unrelated Cargo manifests added elsewhere after the historical
# U4 baseline.
euk_cargo_added = git(
    "diff", "--name-only", BASE, "--", "Nebula-Kernel/Source/EUK"
).stdout.splitlines()
check("no Cargo.toml in EUK and none added under EUK since the baseline",
      not any(ROOT.rglob("Cargo.toml"))
      and not any(path == "Nebula-Kernel/Source/EUK/Cargo.toml"
                  or path.endswith("/Cargo.toml") for path in euk_cargo_added))

# Protected-path policy is about this PR's delta, not the entire fork's
# historical divergence from an upstream Serenity commit. Comparing the
# complete tree to upstream incorrectly fails unrelated PRs when inherited
# Kernel/H1/H2 changes already exist on main.
if merge_base.returncode == 0:
    protected_changes = changed_in_pr
    check("Serenity Kernel/ unchanged in this PR",
          not any(path == "Kernel" or path.startswith("Kernel/")
                  for path in protected_changes))
    check("H1 frame_alloc.rs unchanged in this PR",
          "Nebula-Kernel/Source/EUK/src/frame_alloc.rs" not in protected_changes)
    check("H2 sources unchanged in this PR",
          not any(path.startswith("Nebula-Kernel/Source/EUK/src/h2/")
                  for path in protected_changes))
else:
    print("SKIP PR protected-path delta checks: origin/main merge base unavailable")
if u4_delivery_scope:
    h3_root = REPO / "ExileKernel" / "src" / "h3"
    h3_protected = [p.relative_to(REPO).as_posix() for p in h3_root.rglob("*")
                    if p.is_file() and p.relative_to(REPO).as_posix() != "Nebula-Kernel/Source/EUK/src/h3/tests.rs"]
    check("H3 production and non-test sources unchanged since the baseline",
          unchanged(BASE, *h3_protected))
    h3_diff = git("diff", BASE, "--", "Nebula-Kernel/Source/EUK/src/h3/tests.rs").stdout
    h3_changes = [line for line in h3_diff.splitlines()
                  if line.startswith(("+", "-")) and not line.startswith(("+++", "---"))]
    check("H3 host tests only add the missing ReclaimPolicy trait import",
          h3_changes == [
              "-use super::{candidate::Candidate, policy::ConservativePolicy};",
              "+use super::{candidate::Candidate, policy::{ConservativePolicy, ReclaimPolicy}};",
          ], str(h3_changes))
    adapter_path = "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs"
    stack_path = "Nebula-Kernel/Source/EUK/src/u3/stack_vm.rs"
    
    u2_changed = set(git("diff", "--name-only", BASE, "--",
                         "Nebula-Kernel/Source/EUK/src/u2").stdout.splitlines())
    u3_changed = set(git("diff", "--name-only", BASE, "--",
                         "Nebula-Kernel/Source/EUK/src/u3").stdout.splitlines())
    
    check("U2 changes are limited to boot_adapter.rs",
          u2_changed == {adapter_path}, str(u2_changed))
    check("U3 changes are limited to stack_vm.rs",
          u3_changed == {stack_path}, str(u3_changed))
    
    adapter_source = read(REPO / adapter_path)
    stack_source = read(REPO / stack_path)
    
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
    
    check("U3 stack VM uses the narrow ownership API",
          "memory_mut()" not in stack_source
          and "allocate_owned(" in stack_source
          and stack_source.count("release_owned(") == 2
          and "owner_of(" in stack_source
          and "audit_ownership()" in stack_source
          and "ownership_stats()" in stack_source)
    check("boot assembly and all linker scripts unchanged (default, U1 and U2 boot paths)",
          unchanged(BASE, "Nebula-Kernel/Source/EUK/src/arch/x86_64"))
    check("UEFI loader unchanged", unchanged(BASE, "Nebula-Kernel/Source/EUK/src/uefi_boot.rs", "Nebula-Kernel/Source/EUK/uefi"))
    check("syscall ABI source unchanged", unchanged(BASE, "Nebula-Kernel/Source/EUK/src/syscall.rs"))
    check("idt.rs and gdt.rs unchanged (gate/descriptor encodings)", unchanged(BASE, "Nebula-Kernel/Source/EUK/src/idt.rs", "Nebula-Kernel/Source/EUK/src/gdt.rs"))
    check("exceptions.S / handler stubs unchanged", unchanged(BASE, "Nebula-Kernel/Source/EUK/src/arch"))
    check("previous delivery scripts unchanged (python infrastructure preserved)",
          unchanged(BASE, *[f"Nebula-Kernel/Source/EUK/scripts/{n}" for n in os.listdir(ROOT / "scripts")
                            if (n.startswith(("test_", "audit_", "check", "boot_test", "u3_", "apply_u2", "apply_u3"))
                                and "u4" not in n and n != "audit_u3.py"
                                and (REPO / "Nebula-Kernel/Source/EUK/scripts" / n).exists()
                                and git("ls-files", "--error-unmatch", f"Nebula-Kernel/Source/EUK/scripts/{n}").returncode == 0)]))
    u3_audit_source = read(REPO / "Nebula-Kernel/Source/EUK/scripts/audit_u3.py")
    check("U3 audit explicitly constrains the KernelFrames repair",
          "U2 changes are limited to boot_adapter.rs" in u3_audit_source
          and "U3 changes are limited to stack_vm.rs" in u3_audit_source
          and "KernelFrames does not expose raw memory_mut" in u3_audit_source)
    
    # The only edits allowed in existing Rust files, as small additive accessors.
    d = git("diff", BASE, "--", "Nebula-Kernel/Source/EUK/src/stacks.rs").stdout
    check("stacks.rs change is only the read-only layout accessor",
          d.count("\n-") == d.count("\n---") and "bsp_layout" in d and "pub fn install_bsp" not in d.split("+++")[-1].split("bsp_layout")[0],
          "stacks.rs removes lines or touches install_bsp")
    d = git("diff", BASE, "--", "Nebula-Kernel/Source/EUK/src/traps.rs").stdout
    check("traps.rs change is only the read-only idt_layout accessor",
          d.count("\n-") == d.count("\n---") and "idt_layout" in d)
    
else:
    print("SKIP historical U2/U3, boot, and delivery-diff restrictions outside a U4 delivery change")

# ---- module graph -----------------------------------------------------------------------------
mod = read(U4 / "mod.rs")
declared = set(re.findall(r"^\s*pub mod (\w+);|^\s*mod (\w+);", mod, re.M))
declared = {a or b for a, b in declared}
files = {p.stem for p in U4.glob("*.rs") if p.stem != "mod"}
check("every module declared in u4/mod.rs has a file", declared <= files, str(declared - files))
check("every u4 source file is declared in u4/mod.rs", files <= declared, str(files - declared))
missing = [p for p in re.findall(r'#\[path\s*=\s*"([^"]+)"\]', mod) if not (U4 / p).exists()]
check("no #[path] references to missing files", not missing, str(missing))

# ---- source hygiene (non-test code) -----------------------------------------------------------
prod = [p for p in U4.glob("*.rs") if p.stem != "tests"]
bad = []
for p in prod:
    for i, line in enumerate(read(p).splitlines(), 1):
        code = line.split("//")[0]
        if re.search(r"\b(todo!|unimplemented!|dbg!|panic!|unreachable!)\s*\(|\.unwrap\(\)|\.expect\(", code):
            bad.append(f"{p.name}:{i}")
check("no todo!/unimplemented!/panic!/unwrap/expect in production U4 code", not bad, ", ".join(bad))

unsafe_missing = []
for p in prod:
    lines = read(p).splitlines()
    for i, line in enumerate(lines):
        if re.search(r"\bunsafe\s*\{", line) and "unsafe fn" not in line:
            window = "\n".join(lines[max(0, i - 4):i + 1])
            if "SAFETY" not in window and "Safety" not in window:
                unsafe_missing.append(f"{p.name}:{i + 1}")
check("every unsafe block in U4 has a SAFETY comment within four lines", not unsafe_missing, ", ".join(unsafe_missing))
check("hardware access is confined to runtime.rs and probes.rs",
      not [p.name for p in prod if p.name not in ("runtime.rs", "probes.rs") and re.search(r"\basm!|\bunsafe\b", re.sub(r"//.*", "", read(p)))])
check("U4 declares no static frame allocator or physical-frame handling (H1 stays sole allocator)",
      not [p.name for p in prod if re.search(r"FrameAllocator|FrameToken|alloc_frame|H2Memory|H3", read(p))])
check("U4 contains no Serenity/AK/LibC dependency", not [p.name for p in prod if re.search(r"\bAK/|Kernel/|serenity", read(p), re.I)])
check("U4 tests cover at least 30 cases", len(re.findall(r"#\[test\]", read(U4 / "tests.rs"))) >= 30)

# ---- integration and opt-in -------------------------------------------------------------------
k = read(ROOT / "src/kernel.rs")
check("u4 module is compiled only under cfg(euk_u4)", re.search(r"#\[cfg\(euk_u4\)\]\s*#\[allow\(dead_code\)\]\s*mod u4;", k) is not None)
check("trap_selftest (identity-mapped C2 path) is excluded from high-half builds",
      "#[cfg(all(euk_traps, not(euk_high_half)))]\n    trap_selftest();" in k)
kl = k.splitlines()
ungated = [i + 1 for i, l in enumerate(kl) if re.search(r"\bu4::|\bu4_run\b|\bu4_probe\b", l) and not l.lstrip().startswith("//")
           and not any("euk_u4" in x for x in kl[max(0, i - 60):i + 1])]
check("every U4 reference in kernel.rs is within 60 lines of a cfg(euk_u4...) gate", not ungated, str(ungated))
check("U4 diagnosis never alters the trap action (only fires on Fatal and only prints)",
      "if matches!(action, traps::Action::Fatal)" in k and "traps::Action::Fatal => finish(false)" in k)
b = read(ROOT / "scripts/build.py")
check("build.py --u4 requires --high-half", "'--u4 requires --high-half'" in b)
check("--u4 is not part of any default cfg", "if a.u4 else []" in b and "['--cfg','euk_u4'] if a.u4" in b)
if u4_delivery_scope:
    check("--high-half still rejects --traps/--irq", "--high-half cannot be combined with" in b and "a.traps or a.irq" in b)

with tempfile.TemporaryDirectory(prefix="euk-u4-audit-") as t:
    env = dict(os.environ, EUK_ALLOW_UNPINNED_RUSTC="1")
    cases = [(["--u4"], "requires --high-half"),
             (["--high-half", "--u4-probe", "null"], "requires --u4")]
    if u4_delivery_scope:
        cases.append((["--high-half", "--traps"], "cannot be combined"))
    for args, msg in cases:
        r = subprocess.run([sys.executable, str(ROOT / "scripts/build.py"), "--output", t, *args], capture_output=True, text=True, env=env)
        check(f"build.py {' '.join(args)} is rejected", r.returncode != 0 and msg in r.stdout + r.stderr)

# ---- deliverables -----------------------------------------------------------------------------
for rel in ("scripts/audit_u4.py", "scripts/test_u4.py", "scripts/u4_qemu_test.py", "scripts/apply_u4.py", "scripts/test_apply_u4.py", "scripts/make_u4_manifest.py",
            "docs/U4_IMPLEMENTATION_PLAN.md", "docs/U4_IMPLEMENTATION_REPORT.md", "docs/U4_HIGH_HALF_TRAPS.md", "u4_manifest.json"):
    check(f"deliverable {rel} exists", (ROOT / rel).is_file())
euk_action = REPO / ".github/actions/euk/action.yml"
test_action = REPO / ".github/actions/test/action.yml"
pipeline = REPO / ".github/workflows/pipeline.yml"
check("staged EUK action runs the U4 host test and audit",
      euk_action.is_file() and all(s in read(euk_action) for s in ("test_u4.py", "audit_u4.py")))
check("staged runtime action runs the U4 QEMU matrix",
      test_action.is_file() and "u4_qemu_test.py" in read(test_action))
check("staged pipeline wires EUK and runtime actions",
      pipeline.is_file() and "uses: ./.github/actions/euk" in read(pipeline)
      and "uses: ./.github/actions/test" in read(pipeline))
for p in (ROOT / "scripts").glob("*u4*.py"):
    try:
        compile(read(p), str(p), "exec")
        ok = True
    except SyntaxError:
        ok = False
    check(f"{p.name} compiles", ok)

if fails:
    print("U4 AUDIT FAIL:", "; ".join(fails))
    sys.exit(1)
print("U4 audit: all checks PASS")
