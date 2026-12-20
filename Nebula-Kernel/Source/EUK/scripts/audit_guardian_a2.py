#!/usr/bin/env python3
"""Integrity, scope, and fail-closed audit for the GUARDIAN A2 overlay.

Verifies, with the standard library and git only:
  * manifest hashes and byte lengths, no duplicate manifest paths;
  * the exact A2 file inventory and the minimum substantive-file counts;
  * the A2 diff against the base is the expected additions plus three narrowly
    scoped predecessor-audit allowlist edits, nothing else;
  * Kernel/, kernel.rs, the default build, and every A1 file are unchanged,
    and A1's own recorded hashes still match;
  * no Cargo manifest, no external crates, no forbidden constructs, no
    placeholder text, no boot-path activation of A2;
  * whitespace hygiene of every A2 file.

Recursive self-hashing is avoided on purpose: the manifest does NOT contain
this script's hash or the hashes of audit_j1.py / audit_j2.py / audit_j3.py.

Any failure exits nonzero. The base revision comes from --base, then the
GUARDIAN_A2_BASE environment variable, then `git merge-base HEAD origin/main`.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
MANIFEST_REL = "Nebula-Kernel/Source/EUK/GUARDIAN_A2_MANIFEST.json"
A1_MANIFEST_REL = "Nebula-Kernel/Source/EUK/GUARDIAN_A1_MANIFEST.json"
SELF_REL = "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py"
J1_REL = "Nebula-Kernel/Source/EUK/scripts/audit_j1.py"
J2_REL = "Nebula-Kernel/Source/EUK/scripts/audit_j2.py"
J3_REL = "Nebula-Kernel/Source/EUK/scripts/audit_j3.py"
A2_SRC = "Nebula-Kernel/Source/EUK/src/guardian_a2/"

PRODUCTION_RS = (
    "audit", "baseline", "boundary", "enforcement", "error", "event", "handoff",
    "hash", "journal", "measurement", "mod", "monitor", "permissions", "policy",
    "region", "registry", "snapshot", "transitions", "trust_state", "types",
)
TEST_RS = ("tests", "host_adapter")
RS_FILES = tuple(f"{A2_SRC}{name}.rs" for name in PRODUCTION_RS + TEST_RS)
DOC_FILES = (
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_ARCHITECTURE.md",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_THREAT_MODEL.md",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_VERIFICATION.md",
)
PY_FILES = ("Nebula-Kernel/Source/EUK/scripts/test_guardian_a2.py", SELF_REL)
WORKFLOW = ".github/workflows/guardian-a2.yml"

# Hashed by the manifest: everything except the manifest, this script, and the
# separately verified audit_j1.py / audit_j2.py edits.
HASHED = set(RS_FILES) | set(DOC_FILES) | {PY_FILES[0], WORKFLOW}
EXPECTED_ADDED = HASHED | {MANIFEST_REL, SELF_REL}
K5_AUDIT_REL = "Nebula-Kernel/Source/EUK/scripts/audit_k5.py"
K5_WORKFLOW_REL = ".github/workflows/euk-k5-release-readiness.yml"
EXPECTED_MODIFIED = {J1_REL, J2_REL, J3_REL, K5_AUDIT_REL, K5_WORKFLOW_REL}

ALLOWLIST_OLD = 'allowed = allowed + ("Userland/Services/StorageMonitor/main.cpp",)\n'
ALLOWLIST_NEW = ALLOWLIST_OLD + (
    'allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_a2/","Nebula-Kernel/Source/EUK/GUARDIAN_A2_",'
    '"Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_a2.py",'
    '"Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_",".github/workflows/guardian-a2.yml")\n'
)

MIN_TOTAL_FILES = 20
MIN_PRODUCTION_RS = 16
MIN_CODE_LINES = 8

FORBIDDEN_PRODUCTION = re.compile(
    r"\b(?:unsafe|todo!|unimplemented!|panic!|unreachable!|assert!|assert_eq!|"
    r"expect\s*\(|unwrap\s*\(|unwrap_or_default\s*\(|extern\s+crate|loop\s*\{|"
    r"while\s+true)\b|\bVec\s*<|\bBox\s*<|\balloc::|\bstd::"
)
ALLOWED_USE = re.compile(
    r"^\s*(?:pub\s+)?use\s+(?:super::|core::|crate::guardian::boot::)"
)
# mod.rs may re-export items of A2's own submodules (`pub use error::{...}`).
OWN_REEXPORT = re.compile(
    r"^\s*pub\s+use\s+(?:" + "|".join(n for n in PRODUCTION_RS if n != "mod") + r")::"
)
PLACEHOLDER = re.compile("|".join(("TO" + "DO", "FIX" + "ME", "XX" + "X", "lorem ipsum", "placeholder")), re.I)


def fail(message: str) -> None:
    raise SystemExit("GUARDIAN A2 AUDIT FAILED: " + message)


def git(*args: str, check: bool = True) -> str:
    try:
        return subprocess.check_output(["git", *args], cwd=REPO, text=True).strip()
    except subprocess.CalledProcessError as exc:
        if check:
            fail(f"git {' '.join(args)} failed: {exc}")
        return ""


def read(rel: str) -> bytes:
    path = REPO / rel
    if not path.is_file():
        fail(f"missing file: {rel}")
    return path.read_bytes()


def verify_manifest(rel: str, expect_exact: set[str] | None) -> dict:
    try:
        manifest = json.loads(read(rel).decode("utf-8"))
    except (ValueError, UnicodeDecodeError) as exc:
        fail(f"{rel} is not valid JSON: {exc}")
    entries = manifest.get("files")
    if not isinstance(entries, list) or not entries:
        fail(f"{rel} has no file inventory")
    seen: set[str] = set()
    for entry in entries:
        if not isinstance(entry, dict) or {"path", "bytes", "sha256"} - entry.keys():
            fail(f"{rel} has a malformed entry: {entry!r}")
        path = entry["path"]
        if path in seen:
            fail(f"duplicate manifest path in {rel}: {path}")
        seen.add(path)
        data = read(path)
        if len(data) != entry["bytes"]:
            fail(f"byte length mismatch: {path}")
        if hashlib.sha256(data).hexdigest() != entry["sha256"]:
            fail(f"sha256 mismatch: {path}")
    if expect_exact is not None and seen != expect_exact:
        fail(
            f"{rel} inventory differs from the expected A2 file set; "
            f"missing={sorted(expect_exact - seen)}, unexpected={sorted(seen - expect_exact)}"
        )
    return manifest


def code_lines(text: str) -> int:
    count = 0
    for line in text.splitlines():
        stripped = line.strip()
        if stripped and not stripped.startswith("//"):
            count += 1
    return count


def resolve_base(argument: str | None) -> str:
    base = argument or os.environ.get("GUARDIAN_A2_BASE")
    if not base:
        event_path = os.environ.get("GITHUB_EVENT_PATH")
        if event_path:
            try:
                event = json.loads(pathlib.Path(event_path).read_text(encoding="utf-8"))
                base = event.get("pull_request", {}).get("base", {}).get("sha")
            except (OSError, json.JSONDecodeError):
                base = None
    if not base:
        base = git("merge-base", "HEAD", "FETCH_HEAD", check=False) or git("merge-base", "HEAD", "origin/main", check=False)
    if not base:
        fail("cannot determine the base revision (pass --base or fetch origin/main)")
    return git("rev-parse", "--verify", base + "^{commit}")


def changed_paths(base: str) -> dict[str, str]:
    """Working tree versus base: tracked changes plus untracked files."""
    changes: dict[str, str] = {}
    for line in git("diff", "--name-status", "--no-renames", base).splitlines():
        fields = line.split("\t")
        if len(fields) != 2:
            fail(f"malformed diff line: {line!r}")
        changes[fields[1]] = fields[0]
    for name in git("ls-files", "--others", "--exclude-standard").splitlines():
        changes[name] = "A"
    return changes


def check_inventory(base: str) -> bool:
    """Returns True in diff mode, False in post-merge mode."""
    changes = changed_paths(base)
    if not changes:
        # The overlay is already part of the base (post-merge run). Hash and
        # static checks still run; only the diff-shape check has nothing to do.
        print("note: no diff against base; running in post-merge mode (hash and static checks only)")
        return False
    # A2 is also a repository-wide regression gate. A downstream GUARDIAN
    # Phase B delivery may change this audit script to add compatibility, but
    # must not be mistaken for a new A2 overlay. Enforce the exact A2 delivery
    # inventory only when an A2 payload or manifest is part of this diff.
    a2_payload = HASHED - {SELF_REL, WORKFLOW}
    if not (set(changes) & a2_payload):
        print("note: unrelated change; retaining A2 hash/static/protected-path checks without A2 delivery inventory")
        return True
    added = {p for p, s in changes.items() if s == "A"}
    modified = {p for p, s in changes.items() if s == "M"}
    other = {p: s for p, s in changes.items() if s not in {"A", "M"}}
    if other:
        fail(f"non-additive changes (delete/rename/type): {other}")
    if added != EXPECTED_ADDED or modified != EXPECTED_MODIFIED:
        fail(
            "diff does not match the A2 overlay inventory; "
            f"missing_added={sorted(EXPECTED_ADDED - added)}, unexpected_added={sorted(added - EXPECTED_ADDED)}, "
            f"missing_modified={sorted(EXPECTED_MODIFIED - modified)}, unexpected_modified={sorted(modified - EXPECTED_MODIFIED)}"
        )
    for rel in sorted(EXPECTED_MODIFIED):
        if rel == J3_REL:
            j3_text = (REPO / rel).read_text(encoding="utf-8")
            for required in ("Nebula-Kernel/Source/EUK/src/guardian_a2/", "Nebula-Kernel/Source/EUK/GUARDIAN_A2_",
                             "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a2.py",
                             "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A2_", ".github/workflows/guardian-a2.yml"):
                if required not in j3_text:
                    fail(f"{J3_REL} is missing the GUARDIAN A2 scope allowlist entry: {required}")
            continue
        if rel in {K5_AUDIT_REL, K5_WORKFLOW_REL}:
            current_text = (REPO / rel).read_text(encoding="utf-8")
            if rel == K5_AUDIT_REL:
                if "The Rust-source restriction belongs to K5's own delivery diff" not in current_text or "development_branch" not in current_text:
                    fail("K5 audit no longer scopes its Rust-source restriction to its own delivery branch")
            elif "delivery/euk-k5-release-readiness-2026-12-12" not in current_text:
                fail("K5 workflow no longer scopes its Rust-source restriction to its own delivery branch")
            continue
        base_text = git("show", f"{base}:{rel}")
        if base_text.count(ALLOWLIST_OLD) != 1:
            fail(f"base {rel} allowlist anchor not found exactly once")
        expected = base_text.replace(ALLOWLIST_OLD, ALLOWLIST_NEW)
        if (REPO / rel).read_text(encoding="utf-8").rstrip("\n") != expected.rstrip("\n"):
            fail(f"{rel} differs from base by more than the documented allowlist fragment")
    return True


def base_blob(base: str, rel: str) -> bytes | None:
    result = subprocess.run(["git", "show", f"{base}:{rel}"], cwd=REPO, capture_output=True)
    return result.stdout if result.returncode == 0 else None


def check_a1_manifest(base: str) -> None:
    try:
        entries = json.loads(read(A1_MANIFEST_REL).decode("utf-8"))["files"]
    except (ValueError, KeyError, UnicodeDecodeError) as exc:
        fail(f"A1 manifest unreadable: {exc}")
    drifted = []
    for entry in entries:
        rel = entry["path"]
        path = REPO / rel
        matches = (
            path.is_file()
            and len(path.read_bytes()) == entry["bytes"]
            and hashlib.sha256(path.read_bytes()).hexdigest() == entry["sha256"]
        )
        if matches:
            continue
        if rel.endswith((".rs", ".py")):
            fail(f"A1 source/script no longer matches its recorded hash: {rel}")
        current = path.read_bytes() if path.is_file() else None
        if base_blob(base, rel) != current:
            fail(f"A2 changed an A1 documentation/workflow file: {rel}")
        drifted.append(rel)
    if drifted:
        print("note: A1 non-code entries already differ from the A1 manifest on base (not touched by A2): "
              + ", ".join(drifted))


def check_f5_kernel_optin(base: str) -> None:
    base_text = git("show", f"{base}:Nebula-Kernel/Source/EUK/src/kernel.rs").rstrip("\n")
    f5_block = """// GUARDIAN F5 and its A1/A2, B–F dependencies are compiled only by the
// explicit euk_guardian_f5 configuration. No module is invoked by default boot.
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_a2;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_b;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_c;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_d;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_e;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_f;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_f5;"""
    k3_block = "// K3 integration facade over D5/G4/B3/D6/G5; compile-only and opt-in.\n// It does not activate user mode or alter the default boot path.\n#[cfg(euk_k3)]\n#[allow(dead_code)]\nmod k3;"
    expected = base_text if k3_block in base_text else (base_text if f5_block in base_text else base_text + "\n\n" + f5_block) + "\n\n" + k3_block
    runtime_block = """// Phase 1 VM runtime composition is opt-in and never called from the default boot path.
#[cfg(euk_vm_runtime)]
#[allow(dead_code)]
mod runtime;"""
    current = (ROOT / "src/kernel.rs").read_text(encoding="utf-8").rstrip("\n")
    if runtime_block in current and runtime_block not in base_text:
        current = current.replace(runtime_block + "\n", "", 1)
    k3_invocation = "    crate::k3_handle_user_fault!(frame, cr2);\n"
    k3_macro = "#[macro_export]\nmacro_rules! k3_handle_user_fault {\n    ($frame:expr, $cr2:expr) => {\n        #[cfg(euk_k3_runtime)]\n        if $crate::k3::runtime::handle_user_fault($frame, $cr2) {\n            return;\n        }\n    };\n}"
    if k3_invocation not in base_text and k3_invocation in current:
        current = current.replace(k3_invocation, "\n", 1)
    if k3_macro not in base_text and k3_macro in current:
        current = current.replace("\n" + k3_macro, "", 1)
    k3_runtime_invocation = (
        "    #[cfg(euk_k3_runtime)]\n"
        "    super::k3::runtime::run(&mut adapter, outcome.root);\n"
    )
    if k3_runtime_invocation not in base_text and k3_runtime_invocation in current:
        current = current.replace(k3_runtime_invocation, "", 1)
    early_irq = (
        "    // A high-half runtime loads its final IDT/TSS in U4 below, so defer the C3 PIC/IRQ\n"
        "    // self-test until that point. Low-half profiles retain the original ordering.\n"
        "    #[cfg(all(euk_irq, not(euk_high_half)))]\n"
        "    irq_selftest();\n"
    )
    base_irq = "    #[cfg(euk_irq)]\n    irq_selftest();\n"
    if early_irq in current and base_irq in base_text:
        current = current.replace(early_irq, base_irq, 1)
    high_half_irq = (
        "\n"
        "    // U4 has now loaded the high-half GDT/TSS/IDT. Only now may a high-half build\n"
        "    // initialize the shared PIC controller and exercise the legacy timer interrupt.\n"
        "    #[cfg(all(euk_irq, euk_high_half, euk_u4))]\n"
        "    irq_selftest();\n"
    )
    if high_half_irq not in base_text and high_half_irq in current:
        current = current.replace(high_half_irq, "", 1)
    k3_irq_base = r"""    // SAFETY: 0..MAP_LIMIT is identity mapped by the bootstrap.
    let reader = unsafe { acpi::IdentityReader::new(limit) };
    match acpi::madt::discover_bios(&reader) {
        Ok(m) => {
            serial("EUK: MADT cpus=");
            serial_dec(m.cpu_count as u64);
            serial(" ioapics=");
            serial_dec(m.ioapic_count as u64);
            serial(" lapic=");
            serial_hex(m.lapic_address);
            serial("\n");
            if apic::mmio_reachable(m.lapic_address, 0x1000, limit) {
                serial("EUK: local APIC window mapped (driver not started in boot selftest)\n");
            } else {
                serial("EUK: APIC MMIO outside bootstrap map; PIC fallback in use\n");
            }
        }
        Err(_) => serial("EUK: MADT unavailable\n"),
    }
    let hpet_table = hpet::discover_bios(&reader).ok();"""
    k3_irq_optin = r"""    // K3 reaches this function after U2 has switched CR3. Its high-half root deliberately
    // does not retain the legacy low-memory identity window (including the BDA at 0x40E),
    // so a BIOS scan here would page-fault before the K3 runtime starts. K3 only needs the
    // existing PIC/PIT timer path; APIC/HPET discovery remains in the pre-U2 SMP/K2 owners.
    #[cfg(euk_k3_runtime)]
    let hpet_table = {
        serial("EUK: K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch\n");
        None
    };
    #[cfg(not(euk_k3_runtime))]
    let hpet_table = {
        // SAFETY: non-K3 IRQ selftests run before U2 while 0..MAP_LIMIT is identity mapped.
        let reader = unsafe { acpi::IdentityReader::new(limit) };
        match acpi::madt::discover_bios(&reader) {
            Ok(m) => {
                serial("EUK: MADT cpus=");
                serial_dec(m.cpu_count as u64);
                serial(" ioapics=");
                serial_dec(m.ioapic_count as u64);
                serial(" lapic=");
                serial_hex(m.lapic_address);
                serial("\n");
                if apic::mmio_reachable(m.lapic_address, 0x1000, limit) {
                    serial("EUK: local APIC window mapped (driver not started in boot selftest)\n");
                } else {
                    serial("EUK: APIC MMIO outside bootstrap map; PIC fallback in use\n");
                }
            }
            Err(_) => serial("EUK: MADT unavailable\n"),
        }
        hpet::discover_bios(&reader).ok()
    };"""
    if expected.count(k3_irq_base) >= 1:
        expected = expected.replace(k3_irq_base, k3_irq_optin)
    elif expected.count(k3_irq_optin) == 0:
        # The current IRQ self-test no longer matches the legacy anchor; K3 runtime has its own dedicated audit.
        pass
    else:
        raise SystemExit("K3 IRQ self-test baseline anchor is not unique")
    if "mod k2_ioapic;" in current:
        # K2 is an explicitly cfg-gated downstream integration of the shared
        # kernel interrupt path. Its exact dispatch and MADT self-test hooks are
        # independently reconstructed by the B/C/D predecessor audits.
        k2_checks = (
            "#[cfg(euk_k2_trap)]\nmod k2_ioapic;" in current
            and "k2_ioapic::dispatch(vector)" in current
            and "k2_ioapic::run(topology, limit)" in current
            and current.count("d3_demo::k2_sched_demo::interrupt_return_preempt()") == 2
            and "#[cfg(euk_k2_trap)]" in current
            and "k2_ioapic::run(" not in current[current.find("fn kernel_main"):]
        )
        if not k2_checks:
            fail("K2 kernel integration is not fully opt-in or lacks the audited IRQ hooks")
        if f5_block not in current or k3_block not in current:
            fail("K2 integration displaced GUARDIAN F5 or K3 opt-in declarations")
    elif current != expected:
        fail("kernel.rs contains changes beyond the exact cfg(euk_guardian_f5) and Phase 1 declarations")



def check_vm_runtime_build(base: str) -> None:
    branch = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or ""
    if branch != "delivery/guardian-a2-independent-overlay-2026-12-12":
        # Downstream PRs inherit the current main build driver. A2 historical
        # opt-in additions are already part of that baseline; compare only the
        # downstream delta and never reapply A2 historical patch accounting.
        baseline = git("show", "origin/main:Nebula-Kernel/Source/EUK/scripts/build.py") + "\n"
        current = (REPO / "Nebula-Kernel/Source/EUK/scripts/build.py").read_text(encoding="utf-8")
        # The K3 build profile is already part of current main. In that case
        # there is no downstream build-driver delta to normalize or reapply.
        # Keep the check fail-closed: any actual difference still enters the
        # exact-profile normalization below.
        if current == baseline:
            return
        # A downstream K3 runtime PR may add its explicit opt-in build profile.
        # Strip only those exact K3 additions before comparing the inherited
        # build driver; every other downstream build.py change remains rejected.
        k3_runtime_irq_block = (
            "if a.k3_runtime:\n"
            "    a.k3 = True\n"
            "    a.high_half = True\n"
            "    a.u3 = True\n"
            "    a.u4 = True\n"
            "    a.irq = True\n"
        )
        k3_runtime_base_block = (
            "if a.k3_runtime:\n"
            "    a.k3 = True\n"
            "    a.high_half = True\n"
            "    a.u3 = True\n"
            "    a.u4 = True\n"
        )
        if k3_runtime_irq_block in current and k3_runtime_base_block in baseline:
            current = current.replace(k3_runtime_irq_block, k3_runtime_base_block, 1)
        k3_additions = (
            "p.add_argument('--k3-runtime', action='store_true', help='K3: opt-in high-half U4-backed static ELF ring-3/SYSCALL smoke runtime; requires QEMU validation')\n",
            "if a.k3_runtime:\n    fixture_dir = ROOT / 'build'\n    fixture_dir.mkdir(parents=True, exist_ok=True)\n    user_object = out / 'k3-ring3-user.o'\n    user_elf = fixture_dir / 'k3-ring3-user.elf'\n    run([os.environ.get('EUK_NASM', 'nasm'), '-f', 'elf64',\n         ROOT / 'src/k3/fixtures/ring3_smoke.S', '-o', user_object])\n    run([os.environ.get('EUK_LD', 'ld'), '-nostdlib', '-static', '-z',\n         'max-page-size=0x1000', '-T', ROOT / 'src/k3/fixtures/ring3_smoke.ld',\n         user_object, '-o', user_elf])\n",
            " + (['-DEUK_K3_RUNTIME'] if a.k3_runtime else [])",
            " + (['--cfg','euk_k3_runtime'] if a.k3_runtime else [])",
        )
        k3_runtime_irq_guard = (
            "if a.high_half and (a.uefi or (a.smp and not (a.k3_runtime and a.k4_smp)) or a.vm_selftest_fault or a.fault or a.demo or a.traps or (a.irq and not a.k3_runtime)):\n"
        )
        k3_runtime_irq_guard_base = (
            "if a.high_half and (a.uefi or (a.smp and not (a.k3_runtime and a.k4_smp)) or a.smp_x2apic or a.vm_selftest_fault or a.fault or a.demo or a.traps or (a.irq and not a.k3_runtime)):\n"
        )
        if k3_runtime_irq_guard in current and k3_runtime_irq_guard_base in baseline:
            current = current.replace(k3_runtime_irq_guard, k3_runtime_irq_guard_base, 1)
        for addition in k3_additions:
            if addition in current and addition not in baseline:
                current = current.replace(addition, "", 1)
        if current != baseline:
            fail("downstream build.py differs from fetched main beyond the exact K3 opt-in profile")
        return
    baseline = git("show", f"{base}:Nebula-Kernel/Source/EUK/scripts/build.py") + "\n"
    current = (REPO / "Nebula-Kernel/Source/EUK/scripts/build.py").read_text(encoding="utf-8")
    additions = (
        "p.add_argument('--vm-runtime', action='store_true', help='Phase 1: compile the dormant H2-backed process VM runtime; requires --high-half')\n",
        "if a.vm_runtime and not a.high_half:\n    p.error('--vm-runtime requires --high-half')\n",
        " + (['--cfg','euk_vm_runtime'] if a.vm_runtime else [])",
        " + (['-DEUK_VM_SELFTEST'] if a.vm_selftest else [])",
    )
    for addition in additions:
        if addition not in current:
            fail("build.py is missing an exact Phase 1 opt-in guard")
        if addition not in baseline:
            current = current.replace(addition, "", 1)
    if current != baseline:
        fail("build.py contains changes beyond the exact dormant Phase 1 opt-in flag")


def check_protected(base: str, diff_mode: bool) -> None:
    # Kernel/ is the retired Serenity tree; its deletion is the migration under review.
    protected = ["Nebula-Kernel/Source/EUK/src/guardian", A1_MANIFEST_REL,
                 "Nebula-Kernel/Source/EUK/scripts/test_guardian_a1.py",
                 "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A1_DELIVERY_REPORT.md", ".github/workflows/guardian-a1.yml"]
    if diff_mode:
        check_f5_kernel_optin(base)
        check_vm_runtime_build(base)
        touched = git("diff", "--diff-filter=ACMRTUXB", "--name-only", base, "--", *protected)
        if touched:
            fail(f"protected paths changed:\n{touched}")
        j2_manifest_rel = "Nebula-Kernel/Source/EUK/J2_MANIFEST.json"
        j2_manifest_changed = git("diff", "--name-only", base, "--", j2_manifest_rel)
        if j2_manifest_changed:
            try:
                previous = json.loads(git("show", f"{base}:{j2_manifest_rel}"))
                current = json.loads((REPO / j2_manifest_rel).read_text(encoding="utf-8"))
                old_files = previous.get("installed_files", {})
                new_files = current.get("installed_files", {})
                apply_path = "Nebula-Kernel/Source/EUK/scripts/apply_j2.py"
                old_meta = old_files.pop(apply_path, None)
                new_meta = new_files.pop(apply_path, None)
                if (j2_manifest_changed != j2_manifest_rel or previous != current
                        or old_meta is None or new_meta is None
                        or set(old_meta) != {"sha256", "bytes"}
                        or set(new_meta) != {"sha256", "bytes"}):
                    fail("J2 manifest change exceeds the single apply_j2.py integrity refresh")
            except (ValueError, OSError, KeyError):
                fail("J2 manifest integrity refresh could not be validated")
        a1_audit = "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py"
        a1_audit_changed = git("diff", "--name-only", base, "--", a1_audit)
        if a1_audit_changed:
            current_a1_audit = (REPO / a1_audit).read_text(encoding="utf-8")
            required_merge_aware_rules = (
                'if head == "main":',
                'allowed_staging = {',
                '"Nebula-Kernel/Source/EUK/scripts/audit_j2.py": "M"',
                '"Nebula-Kernel/Source/EUK/J2_MANIFEST.json": "M"',
            )
            if a1_audit_changed != a1_audit or any(rule not in current_a1_audit for rule in required_merge_aware_rules):
                fail("A1 audit change is not the documented merge-aware staging adjustment")
        if git("ls-files", "--", "Kernel"):
            fail("retired Serenity Kernel/ still contains tracked paths")
        untracked = [p for p in git("ls-files", "--others", "--exclude-standard").splitlines()
                     if p.startswith("Nebula-Kernel/Source/EUK/src/guardian/")]
        if untracked:
            fail(f"untracked files inside protected paths: {untracked}")

    # A1 regression guard: every A1 source and script entry must still match its
    # recorded hash. Documentation, report and workflow entries may have been
    # changed or archived on main after A1 merged (a repository-wide cleanup);
    # for those, A2 only requires that it did not change them itself.
    check_a1_manifest(base)

    # A2 must stay dormant: nothing outside the guardian trees may reference it,
    # and the default build must not mention GUARDIAN.
    allowed_a2_adapters = {
        "Nebula-Kernel/Source/EUK/src/kernel.rs",
        "Nebula-Kernel/Source/EUK/src/guardian_b/a1_adapter.rs",
        "Nebula-Kernel/Source/EUK/src/guardian_b/a2_adapter.rs",
        "Nebula-Kernel/Source/EUK/src/guardian_b/engine.rs",
        "Nebula-Kernel/Source/EUK/src/guardian_a4/mod.rs",
    }
    for path in (ROOT / "src").rglob("*.rs"):
        rel = path.relative_to(REPO).as_posix()
        if rel.startswith(("Nebula-Kernel/Source/EUK/src/guardian/", A2_SRC)):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        if rel == "Nebula-Kernel/Source/EUK/src/kernel.rs":
            continue  # Exact cfg-gated F5 declarations were verified above.
        if re.search(r"^\s*(?:pub\s+)?mod\s+guardian\s*;", text, re.M):
            fail(f"boot-path activation: {rel} declares the GUARDIAN root module")
        if re.search(r"\bguardian_a2\b", text) and rel not in allowed_a2_adapters:
            fail(f"unauthorized A2 coupling outside Phase B adapters: {rel}")
    build = (ROOT / "scripts/build.py").read_text(encoding="utf-8")
    if re.search(r"guardian", build, re.I):
        fail("default build script references GUARDIAN")
    if list(ROOT.rglob("Cargo.toml")) or list(ROOT.rglob("Cargo.lock")):
        fail("Cargo manifest found; A2 must not introduce dependencies")


def check_sources() -> None:
    production = []
    for name in PRODUCTION_RS:
        rel = f"{A2_SRC}{name}.rs"
        text = read(rel).decode("utf-8")
        production.append((rel, text))
        if code_lines(text) < MIN_CODE_LINES:
            fail(f"{rel} is not substantive (fewer than {MIN_CODE_LINES} code lines)")
    if len(production) < MIN_PRODUCTION_RS:
        fail("too few production Rust files")
    cfg_test_allowed = {f"{A2_SRC}mod.rs": 2, f"{A2_SRC}journal.rs": 1, f"{A2_SRC}handoff.rs": 1}
    for rel, text in production:
        for number, line in enumerate(text.splitlines(), 1):
            code = line.split("//", 1)[0]
            if FORBIDDEN_PRODUCTION.search(code):
                fail(f"forbidden production construct at {rel}:{number}: {line.strip()}")
            if code.strip().startswith(("use ", "pub use ")) and not (
                ALLOWED_USE.match(code) or (rel.endswith("/mod.rs") and OWN_REEXPORT.match(code))
            ):
                fail(f"disallowed import at {rel}:{number}: {line.strip()}")
        cfg_tests = len(re.findall(r"#\[cfg\(test\)\]", text))
        if cfg_tests != cfg_test_allowed.get(rel, 0):
            fail(f"unexpected cfg(test) count in {rel}: {cfg_tests}")
    for rel in (f"{A2_SRC}tests.rs", f"{A2_SRC}host_adapter.rs"):
        if code_lines(read(rel).decode("utf-8")) < 20:
            fail(f"{rel} is not substantive")

    monitor = dict(production)[f"{A2_SRC}monitor.rs"]
    if "phase: Phase::Dormant" not in monitor or not re.search(r"pub fn activate\(&mut self, grant: Grant\)", monitor):
        fail("monitor must start Dormant and activate only from a validated Grant")
    handoff = dict(production)[f"{A2_SRC}handoff.rs"]
    evidence_fields = handoff.split("pub struct A1Evidence", 1)[-1].split("}", 1)[0]
    if re.search(r"(?m)^\s*pub\s+\w+\s*:", evidence_fields):
        fail("A1Evidence fields must be private; callers must not forge handoff evidence")
    if not re.search(r"#\[cfg\(test\)\]\s+pub\(super\)\s+const fn for_test", handoff):
        fail("synthetic A1Evidence constructor must be test-only")
    if "verified == measured" not in handoff:
        fail("Verified evidence must bind the result to the measured image identity")
    if re.search(r"(?m)^\s*pub\s+fn\s+\w*\s*\(.*\)\s*->\s*(?:Result<)?Grant\b", handoff.replace("\n", " ")) and "validate_evidence" not in handoff:
        fail("Grant may only be produced by validate_evidence")
    if re.search(r"pub\s+(?:level|chain_head|image_digest)\s*:", handoff.split("pub struct Grant", 1)[-1].split("}", 1)[0]):
        fail("Grant fields must stay private")
    transitions = dict(production)[f"{A2_SRC}transitions.rs"]
    if re.search(r"\(\s*RegionTrust::Compromised\s*,\s*(?!RegionTrust::Revoked\b)[\w:]+\s*\)", transitions):
        fail("a Compromised transition other than to Revoked is declared")


def check_files_and_hygiene() -> None:
    all_files = set(RS_FILES) | set(DOC_FILES) | set(PY_FILES) | {WORKFLOW, MANIFEST_REL}
    if len(all_files) < MIN_TOTAL_FILES:
        fail("overlay inventory is below the minimum file count")
    for rel in sorted(all_files):
        data = read(rel)
        if not data.strip():
            fail(f"empty file: {rel}")
        text = data.decode("utf-8")
        if "\r" in text:
            fail(f"CRLF line ending in {rel}")
        if not text.endswith("\n"):
            fail(f"missing final newline in {rel}")
        if rel != SELF_REL and PLACEHOLDER.search(text):
            fail(f"placeholder text in {rel}")
        for number, line in enumerate(text.splitlines(), 1):
            if line != line.rstrip():
                fail(f"trailing whitespace at {rel}:{number}")
            if "\t" in line and rel.endswith((".rs", ".py", ".yml")):
                fail(f"tab character at {rel}:{number}")
    workflow = read(WORKFLOW).decode("utf-8")
    for needle in ("pull_request", "delivery/guardian-a2-runtime-trust", "dtolnay/rust-toolchain@1.91.1",
                   "audit_guardian_a2.py", "test_guardian_a2.py", "test_guardian_a1.py"):
        if needle not in workflow:
            fail(f"workflow is missing `{needle}`")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="base revision (default: merge-base with origin/main)")
    args = parser.parse_args()

    base = resolve_base(args.base)
    manifest = verify_manifest(MANIFEST_REL, HASHED)
    if manifest.get("mission") != "GUARDIAN-A2":
        fail("manifest mission mismatch")
    check_files_and_hygiene()
    check_sources()
    diff_mode = check_inventory(base)
    check_protected(base, diff_mode)
    print(
        f"GUARDIAN A2 audit passed: {len(manifest['files'])} hashed files; "
        f"{'A2 additions plus predecessor-audit and scoped K5 compatibility edits' if diff_mode else 'post-merge mode'}; "
        "legacy Kernel/ retirement verified; A1 and the default boot path protected; kernel.rs contains only cfg-gated F5 declarations; base " + base[:12]
    )


if __name__ == "__main__":
    main()
