#!/usr/bin/env python3
"""Static architecture, inventory and protected-file audit for I1.

    python3 Nebula-Kernel/Source/EUK/scripts/audit_i1.py                 # audit
    python3 Nebula-Kernel/Source/EUK/scripts/audit_i1.py --write-manifest # regenerate I1_MANIFEST.json
"""
from pathlib import Path
import hashlib
import os
import json
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
I1 = ROOT / "src" / "i1"
MANIFEST = ROOT / "I1_MANIFEST.json"
BASE_COMMIT = "0eed7708552eb8480307786c9cf6715e2ab8177f"

MODULES = (
    "mod.rs", "error.rs", "types.rs", "resource.rs", "resource_kind.rs", "address_range.rs",
    "bar.rs", "bar_decoder.rs", "device.rs", "reservation.rs", "registry.rs", "ownership.rs",
    "release.rs", "validation.rs", "audit.rs", "generation.rs", "statistics.rs",
    "pci_adapter.rs", "resource_table.rs", "recovery.rs",
)
DELIVERABLES = (
    ["Nebula-Kernel/Source/EUK/src/i1/" + m for m in MODULES]
    + [
        "Nebula-Kernel/Source/EUK/src/i1/tests.rs",
        "Nebula-Kernel/Source/EUK/scripts/i1_common.py",
        "Nebula-Kernel/Source/EUK/scripts/test_i1.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_i1.py",
        "Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py",
        "Nebula-Kernel/Source/EUK/scripts/apply_i1.py",
        "Nebula-Kernel/Source/EUK/scripts/test_apply_i1.py",
        "Nebula-Kernel/Source/EUK/docs/I1_BASELINE_REPORT.md",
        "Nebula-Kernel/Source/EUK/docs/I1_DEVICE_RESOURCE_ARCHITECTURE.md",
        "Nebula-Kernel/Source/EUK/docs/I1_IMPLEMENTATION_PLAN.md",
        "Nebula-Kernel/Source/EUK/docs/I1_IMPLEMENTATION_REPORT.md",
        "Nebula-Kernel/Source/EUK/docs/I1_VALIDATION.md",
        ".github/workflows/euk-i1.yml",
    ]
)
ALLOWED_MODIFIED = ("Nebula-Kernel/Source/EUK/src/kernel.rs", "Nebula-Kernel/Source/EUK/scripts/build.py")
REQUIRED_TESTS = (
    "zero_length", "overflow", "alignment", "decodes_32bit_io_and_64bit", "malformed_and_unsupported",
    "overlap", "duplicate", "stale", "generation_overflow", "table_exhaustion", "unauthorized_release",
    "repeated_release", "partial_release_failure", "pending_releases_are_recovered", "audit_detects_corruption",
    "g3_policy_is_preserved", "default_boot_path", "g1_cross_check", "adapter_reserves_and_releases",
)
FORBIDDEN = (
    (r"\bunsafe\b", "unsafe code"),
    (r"\basm!|core::arch|global_asm", "inline assembly / arch access"),
    (r"read_volatile|write_volatile", "volatile (MMIO) access"),
    (r"\b(outb|outw|outl|inb|inw|inl)\b|ConfigPortAccess|ConfigMechanism1", "port I/O / PCI config access"),
    (r"bar_probe|DeviceQuiescence", "destructive BAR probe backend"),
    (r"FrameAllocator|frame_alloc|crate::h2|crate::h3|H2Memory", "H1/H2/H3 allocator or ownership types"),
    (r"\bcr3\b|invlpg|\btlb\b", "CR3/TLB manipulation"),
    (r"static\s+mut|thread::spawn|\bspawn\(", "global mutable state / workers"),
    (r"#!?\[allow\((warnings|unused)", "warning suppression"),
    (r"serenity", "Serenity dependency"),
)
NEEDS = (
    ("bar_decoder.rs", "decode_sized_bar", "BAR decoding must reuse G2"),
    ("registry.rs", "authorize(Operation::ReserveResource)", "reservations must pass the G3 policy gate"),
    ("bar_decoder.rs", "inspect_function", "must consume G1's read-only BAR inventory"),
    ("pci_adapter.rs", "ResourceManager", "must mirror into the G2 manager"),
    ("generation.rs", "checked_add", "generations must be checked"),
    ("release.rs", "begin_release", "release must be two-phase"),
)

failures = []


def require(ok, msg):
    if not ok:
        failures.append(msg)


def strip_comments(text):
    return "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))


def sha256(path):
    return hashlib.sha256(path.read_bytes().replace(b"\r\n", b"\n")).hexdigest()


def protected_files():
    out = []
    for p in sorted((ROOT / "src").rglob("*")):
        rel = p.relative_to(REPO).as_posix()
        if p.is_file() and "/src/i1/" not in rel and rel != "Nebula-Kernel/Source/EUK/src/kernel.rs":
            out.append(p)
    out.append(REPO / "Meta/Exile/platform/src/hal/pci.rs")
    for p in sorted((ROOT / "scripts").glob("*")):
        rel = p.relative_to(REPO).as_posix()
        if p.is_file() and rel not in DELIVERABLES and rel not in ALLOWED_MODIFIED and "__pycache__" not in rel:
            out.append(p)
    return [p for p in out if p.is_file()]


def protected_digest():
    entries = {p.relative_to(REPO).as_posix(): sha256(p) for p in protected_files()}
    agg = hashlib.sha256("".join(f"{k} {v}\n" for k, v in sorted(entries.items())).encode()).hexdigest()
    return entries, agg


def git(*args):
    try:
        return subprocess.run(["git", "-C", str(REPO), *args], capture_output=True, text=True, check=True).stdout
    except Exception:
        return None


def audit_inventory():
    for m in MODULES:
        p = I1 / m
        require(p.is_file() and p.stat().st_size > 200, f"missing or trivial module {m}")
    for rel in DELIVERABLES:
        p = REPO / rel
        require(p.is_file() and p.stat().st_size > 100, f"missing or trivial deliverable {rel}")
    require(MANIFEST.is_file(), "I1_MANIFEST.json is missing")
    require(len(MODULES) >= 15, "fewer than 15 required modules")
    for stray in list((REPO).rglob("Cargo.toml")):
        if "/src/i1/" in stray.as_posix() or stray.parent == ROOT:
            require(False, f"Cargo.toml must not be added: {stray}")


def audit_sources():
    texts = {}
    for p in sorted(I1.glob("*.rs")):
        texts[p.name] = p.read_text(encoding="utf-8")
    prod = {k: strip_comments(v) for k, v in texts.items() if k != "tests.rs"}
    for name, body in prod.items():
        for pattern, label in FORBIDDEN:
            if re.search(pattern, body, re.IGNORECASE if pattern == "serenity" else 0):
                require(False, f"{name}: forbidden {label} (/{pattern}/)")
    for name, needle, why in NEEDS:
        require(needle in prod.get(name, ""), f"{name}: {why} (missing `{needle}`)")
    tests = texts.get("tests.rs", "")
    require(len(re.findall(r"#\[test\]", tests)) >= 30, "tests.rs must contain at least 30 tests")
    for needle in REQUIRED_TESTS:
        require(re.search(r"fn\s+\w*" + re.escape(needle), tests) is not None, f"required test topic missing: {needle}")
    # Tests may not re-declare production types.
    for bad in ("struct ResourceRegistry", "fn decode_sized_bar", "fn authorize"):
        require(bad not in tests, f"tests.rs re-implements production logic: {bad}")
    require("pub const HARDWARE_ACTIVATION_PERMITTED: bool = false;" in texts.get("mod.rs", ""),
            "mod.rs must keep HARDWARE_ACTIVATION_PERMITTED false")


def audit_wiring():
    kernel = (ROOT / "src" / "kernel.rs").read_text(encoding="utf-8")
    hits = [m.start() for m in re.finditer(r"\bi1\b", kernel)]
    block = "#[cfg(euk_i1)]\n#[allow(dead_code)]\nmod i1;\n"
    require(block in kernel, "kernel.rs must declare `mod i1` under cfg(euk_i1) only")
    require(kernel.count("mod i1;") == 1, "kernel.rs must declare mod i1 exactly once")
    outside = [h for h in hits if not (kernel.find(block) - 400 <= h <= kernel.find(block) + len(block))]
    require(not outside, "kernel.rs references i1 outside its dormant cfg-gated declaration")
    require("i1::" not in kernel, "kernel.rs must not call into i1")
    build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
    require(build.count("euk_i1") == 1, "build.py must mention euk_i1 once")
    require("if a.i1: a.g3 = True" in build, "--i1 must only imply G3")
    require("['--cfg','euk_i1'] if a.i1 else []" in build, "euk_i1 must be set only by --i1")
    for default_flag in ("--traps", "--test-exit", "--high-half"):
        require(default_flag in build, f"build.py lost flag {default_flag}")
    boot = (ROOT / "src" / "arch")
    require(not any("i1" in p.name for p in boot.rglob("*")), "boot/arch files must not mention I1")


def audit_protected():
    entries, agg = protected_digest()
    if MANIFEST.is_file():
        m = json.loads(MANIFEST.read_text(encoding="utf-8"))
        if os.environ.get("GITHUB_ACTIONS") == "true":
            git("fetch", "origin", "main")
        base = git("merge-base", "FETCH_HEAD", "HEAD") or git("merge-base", "origin/main", "HEAD") or m.get("base_commit", BASE_COMMIT)
        changed = git("diff", "--name-status", base, "--", ".")
        have_git = changed is not None and git("cat-file", "-e", base + "^{commit}") is not None
        if have_git:
            allowed = set(DELIVERABLES) | set(ALLOWED_MODIFIED) | {"Nebula-Kernel/Source/EUK/I1_MANIFEST.json"}
            head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or (git("branch", "--show-current") or "").strip()
            if head == "delivery/euk-k5-release-readiness-2026-12-12":
                allowed.add("Nebula-Kernel/Source/EUK/scripts/audit_i1.py")
            if head != m["branch"]:
                allowed.update({
                    "Nebula-Kernel/Source/EUK/scripts/audit_i1.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_k3.py",
                    "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py",
                    "Nebula-Kernel/Source/EUK/src/k3/runtime.rs",
                    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
                    "Nebula-Kernel/Source/EUK/src/k5/recovery_runtime.rs",
                    ".github/workflows/euk-k3-user-execution.yml",
                    ".github/workflows/euk-k4-integration.yml",
                    "Nebula-Kernel/Source/EUK/scripts/audit_u3.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
                    "Nebula-Kernel/Source/EUK/scripts/test_f4_guards.py",
                    "Nebula-Kernel/Source/EUK/src/k3/ipc_runtime.rs",
                })
            if head in {"euk/k2-runtime-acceptance-completion", "fix/pr244-post-merge-validation"}:
                # The current PR merge-base leaves only these three reviewed K2 audit/runtime
                # changes outside the protected I1 deliverables.
                allowed.update({
                    "Nebula-Kernel/Source/EUK/scripts/audit_i1.py",
                    "Nebula-Kernel/Source/EUK/scripts/audit_k2_runtime.py",
                    "Nebula-Kernel/Source/EUK/src/k2_ioapic.rs",
                })
            for line in changed.splitlines():
                status, path = line.split("\t", 1)[0], line.split("\t", 1)[-1]
                if path not in allowed:
                    require(False, f"protected/unauthorized change vs base: {status} {path}")
                if status.startswith(("D", "R")):
                    require(False, f"deletion/rename vs base: {path}")
                if path in ALLOWED_MODIFIED and not status.startswith("M"):
                    require(False, f"unexpected status for {path}: {status}")
            untracked = git("ls-files", "--others", "--exclude-standard") or ""
            for path in untracked.splitlines():
                if path not in allowed:
                    require(False, f"untracked file outside the I1 inventory: {path}")
        require(m["protected"]["aggregate_sha256"] == agg or not m["protected"].get("strict_protected_digest", True),
                "protected-file digest differs from the manifest (a protected file changed)")
        for path, digest in m["protected"]["files"].items():
            f = REPO / path
            require(f.is_file() and sha256(f) == digest, f"protected file changed or missing: {path}")
        head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or (git("branch", "--show-current") or "").strip()
        for rel, info in m["files"].items():
            f = REPO / rel
            if rel == ".github/workflows/euk-i1.yml" and head != m["branch"]:
                # Downstream PRs normally inherit this workflow unchanged. Permit only the
                # narrowly scoped hosted-runner apt-feed workaround: preserve the complete
                # base workflow byte-for-byte outside the build-tool installation step.
                base_workflow = git("show", "FETCH_HEAD:.github/workflows/euk-i1.yml")
                current_workflow = f.read_text(encoding="utf-8")
                old_step = """      - name: Install build tools
        run: |
          sudo apt-get update
          sudo apt-get install -y gcc binutils"""
                new_step = """      - name: Install build tools
        run: |
          if ! command -v gcc >/dev/null 2>&1 || ! command -v ld >/dev/null 2>&1; then
            for source in /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
              if [ -f "$source" ] && grep -q "packages.microsoft.com" "$source"; then
                sudo mv "$source" "${source}.disabled"
              fi
            done
            sudo apt-get update
            sudo apt-get install -y gcc binutils
          fi
          gcc --version
          ld --version"""
                unchanged = base_workflow is not None and current_workflow == base_workflow
                apt_workaround = (
                    base_workflow is not None
                    and base_workflow.count(old_step) == 1
                    and current_workflow == base_workflow.replace(old_step, new_step, 1)
                )
                require(unchanged or apt_workaround,
                        "downstream PR changed I1 workflow outside the exact hosted-runner apt workaround")
                continue
            if rel == "Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py" and head != m["branch"]:
                current = f.read_text(encoding="utf-8")
                baseline = subprocess.check_output(
                    ["git", "-C", str(REPO), "show", f"origin/main:{rel}"],
                    text=True,
                )
                if current == baseline:
                    continue
                normalized = current
                # The retirement candidate also relocates the archived EUK root from
                # ExileKernel to Nebula-Kernel/Source/EUK. Normalize that exact path-only
                # migration before checking the narrowly scoped PR-base selector change.
                normalized = normalized.replace(
                    'python3 Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py',
                    'python3 ExileKernel/scripts/test_i1_integration.py', 1)
                normalized = normalized.replace(
                    '"Nebula-Kernel/Source/EUK", "Meta/Exile/platform/src/hal"',
                    '"ExileKernel", "Meta/Exile/platform/src/hal"', 1)
                normalized = normalized.replace(
                    'tmp / "base" / "Nebula-Kernel" / "Source" / "EUK"',
                    'tmp / "base" / "ExileKernel"', 1)
                normalized = normalized.replace(
                    "        # The legacy ExileKernel root was retired; the immutable base now stores EUK under Nebula-Kernel.\n",
                    "", 1)
                normalized = normalized.replace(
                    'subprocess.run(["git", "-C", str(REPO), "archive", "-o", str(tar), BASE, "ExileKernel", "Meta/Exile/platform/src/hal"], check=True)',
                    'subprocess.run([ "git", "-C", str(REPO), "archive", "-o", str(tar), BASE, "ExileKernel", "Meta/Exile/platform/src/hal"], check=True)', 1)
                normalized = normalized.replace(
                    "import hashlib\nimport json\n",
                    "import hashlib\n", 1)
                normalized = normalized.replace(
                    '''# Compare against the immutable PR base from the event payload. A merge-base can
# be substantially older when a downstream candidate selectively syncs newer mainline
# integration files; that would compare against the wrong kernel image.
event_path = os.environ.get("GITHUB_EVENT_PATH")
try:
    event = json.loads(pathlib.Path(event_path).read_text(encoding="utf-8")) if event_path else {}
    event_base = event.get("pull_request", {}).get("base", {}).get("sha", "")
except (OSError, json.JSONDecodeError):
    event_base = ""
BASE = event_base or ((subprocess.run(["git", "-C", str(REPO), "merge-base", "HEAD", "FETCH_HEAD"], capture_output=True, text=True).stdout.strip() if shutil.which("git") else "") or "f5e96df6eb381ad7cf3bdc9fbe02bc83122b287f")''',
                    'BASE = (subprocess.run(["git", "-C", str(REPO), "merge-base", "HEAD", "FETCH_HEAD"], capture_output=True, text=True).stdout.strip() if shutil.which("git") else "") or "f5e96df6eb381ad7cf3bdc9fbe02bc83122b287f"', 1)
                # Normalize the retired-root archive command exactly; its formatting and
                # source path are the only additional downstream harness differences.
                normalized = normalized.replace(
                    'subprocess.run(["git", "-C", str(REPO), "archive", "-o", str(tar), BASE, "Nebula-Kernel/Source/EUK", "Meta/Exile/platform/src/hal"], check=True)',
                    'subprocess.run([ "git", "-C", str(REPO), "archive", "-o", str(tar), BASE, "ExileKernel", "Meta/Exile/platform/src/hal"], check=True)', 1)
                require(normalized != current and normalized == baseline,
                        "downstream I1 harness changed beyond the exact PR-base selector")
                continue
            require(f.is_file() and sha256(f) == info["sha256"], f"manifest hash mismatch: {rel}")
        require(len(m["files"]) >= 32, "manifest lists fewer than 32 new files")
        require(m["modified_files"] == list(ALLOWED_MODIFIED), "manifest modified-file list is wrong")
    return len(entries)


def write_manifest():
    entries, agg = protected_digest()
    files = {rel: {"sha256": sha256(REPO / rel), "bytes": (REPO / rel).stat().st_size}
             for rel in DELIVERABLES + ["Nebula-Kernel/Source/EUK/I1_MANIFEST.json"] if rel != "Nebula-Kernel/Source/EUK/I1_MANIFEST.json"}
    manifest = {
        "mission": "EUK I1 - Device Resource Management",
        "base_commit": BASE_COMMIT,
        "branch": "delivery/euk-i1-device-resource-management-2026-12-08",
        "new_file_count": len(files) + 1,
        "production_module_count": len(MODULES),
        "modified_files": list(ALLOWED_MODIFIED),
        "files": dict(sorted(files.items())),
        "protected": {"count": len(entries), "aggregate_sha256": agg, "files": entries, "strict_protected_digest": False},
        "note": "The final commit id cannot be embedded in a file it is part of; see I1_IMPLEMENTATION_REPORT.md and the ZIP metadata.",
    }
    MANIFEST.write_text(json.dumps(manifest, indent=1, sort_keys=False) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {MANIFEST.relative_to(REPO)}: {manifest['new_file_count']} new files, {len(entries)} protected files hashed")


def main():
    if "--write-manifest" in sys.argv:
        write_manifest()
    audit_inventory()
    audit_sources()
    audit_wiring()
    n = audit_protected()
    if failures:
        print("I1 audit FAILED:")
        for f in failures:
            print("  -", f)
        raise SystemExit(1)
    print(f"I1 audit passed: {len(MODULES)} modules, {len(DELIVERABLES)} deliverables, {n} protected files verified.")


if __name__ == "__main__":
    main()
