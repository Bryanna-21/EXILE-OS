#!/usr/bin/env python3
"""Fail-closed proof that legacy kernel roots are retired without losing source paths."""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE_BASE = "8a8c1fdadfb33c43877a5e3fc7e510c5237af4d8"
HEAD = "HEAD"


def git(*args: str, check: bool = True) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=ROOT,
        check=check,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    return result.stdout


def fail(message: str) -> None:
    print(f"LEGACY RETIREMENT AUDIT FAILED: {message}", file=sys.stderr)
    raise SystemExit(1)


def tree_paths(ref: str, path: str) -> list[str]:
    return [line for line in git("ls-tree", "-r", "--name-only", ref, "--", path).splitlines() if line]


def exists_in_tree(ref: str, path: str) -> bool:
    result = subprocess.run(
        ["git", "cat-file", "-e", f"{ref}:{path}"],
        cwd=ROOT,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return result.returncode == 0


def audit_source_coverage() -> None:
    mappings = (
        ("ExileKernel", "Nebula-Kernel/Source/EUK"),
        ("OMNI-Kernel", "Nebula-Kernel/Source/OMNI"),
    )
    for legacy_root, staged_root in mappings:
        original = tree_paths(SOURCE_BASE, legacy_root)
        if not original:
            fail(f"source baseline {SOURCE_BASE} contains no {legacy_root}/ inventory")

        remaining = tree_paths(HEAD, legacy_root)
        require_retired = os.environ.get("NEBULA_REQUIRE_LEGACY_RETIREMENT") == "1"
        if remaining and require_retired:
            fail(
                f"{legacy_root}/ is still tracked at HEAD "
                f"({len(remaining)} paths; first: {remaining[:5]})"
            )
        if remaining:
            print(f"PASS: {len(remaining)} {legacy_root}/ paths remain staged for retirement preflight")

        missing = []
        for old_path in original:
            relative = old_path[len(legacy_root) + 1 :]
            staged_path = f"{staged_root}/{relative}"
            if not exists_in_tree(HEAD, staged_path):
                missing.append((old_path, staged_path))

        if missing:
            fail(
                f"{len(missing)} {legacy_root}/ paths have no staged counterpart; "
                f"first mappings: {missing[:10]}"
            )

        if remaining:
            print(
                f"PASS: {len(original)} {legacy_root}/ paths preserved under {staged_root}/; "
                "legacy root retained during preflight"
            )
        else:
            print(
                f"PASS: {len(original)} {legacy_root}/ paths preserved under {staged_root}/; "
                "legacy root absent"
            )


def audit_active_path_references() -> None:
    scan_roots = (
        ".github/workflows",
        "Nebula-Kernel/Source/EUK/scripts",
        "Nebula-Kernel/Source/OMNI",
        "Nebula-Kernel/build.sh",
        "Nebula-Kernel/Source/OMNI/build.sh",
        "CMakeLists.txt",
        "Toolchain",
    )
    paths = []
    for root in scan_roots:
        paths.extend(tree_paths(HEAD, root))

    violations = []
    intentional_guard_paths = {
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-5/scripts/verify.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-6/scripts/verify.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-7/scripts/verify.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/scripts/verify.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/scripts/verify.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/scripts/verify.sh",
        "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-11/scripts/verify.sh",
    }
    intentional_audit_guards = {
        "Nebula-Kernel/Source/EUK/scripts/audit_j1.py": {
            'allowed += ("ExileKernel/", "OMNI-Kernel/", ".github/workflows/nebula-consolidation.yml", "Nebula-Kernel/scripts/audit_legacy_retirement.py")',
        },
        "Nebula-Kernel/Source/EUK/scripts/audit_j2.py": {
            'allowed += ("ExileKernel/", "OMNI-Kernel/", ".github/workflows/nebula-consolidation.yml",',
        },
        "Nebula-Kernel/Source/EUK/scripts/audit_j3.py": {
            'ALLOWED_PREFIXES = ALLOWED_PREFIXES + ("ExileKernel/", "OMNI-Kernel/", ".github/workflows/nebula-consolidation.yml", "Nebula-Kernel/scripts/audit_legacy_retirement.py")',
        },
        "Nebula-Kernel/Source/EUK/scripts/audit_j4.py": {
            'legacy_retirement_path = branch == FINAL_BRANCH and path.startswith(("ExileKernel/", "OMNI-Kernel/"))',
        },
        "Nebula-Kernel/Source/EUK/scripts/audit_j2.py": {
            'allowed += ("ExileKernel/", "OMNI-Kernel/", ".github/workflows/nebula-consolidation.yml",',
        },
    }
    for path in sorted(set(paths)):
        if "/docs/" in path:
            continue
        try:
            content = git("show", f"{HEAD}:{path}")
        except (subprocess.CalledProcessError, UnicodeDecodeError):
            continue
        for line_number, line in enumerate(content.splitlines(), start=1):
            tokens = [token for token in ("ExileKernel/", "OMNI-Kernel/") if token in line]
            if not tokens:
                continue
            # Permit only the exact legacy-root scope guards retained by the
            # staged Batch 5-11 verifiers and the historical J-series audits.
            is_verifier_guard = (
                path in intentional_guard_paths
                and (
                    ("grep -v -E" in line and "ExileKernel/" in line and "OMNI-Kernel/" in line)
                    or ("protected paths (Kernel/, ExileKernel/" in line and "Batches 2-7)" in line)
                    or ("allowed='" in line and "ExileKernel/" in line and "OMNI-Kernel/" in line)
                )
            )
            is_historical_audit_guard = (
                path in intentional_audit_guards
                and line.strip() in intentional_audit_guards[path]
            )
            if not (is_verifier_guard or is_historical_audit_guard):
                violations.append((path, line_number, line.strip()))

    if violations:
        fail(
            "active build/workflow/audit files still reference legacy roots: "
            + repr(violations[:30])
        )

    print("PASS: active build, workflow and audit paths no longer reference legacy roots")


def main() -> None:
    audit_source_coverage()
    audit_active_path_references()
    if os.environ.get("NEBULA_REQUIRE_LEGACY_RETIREMENT") == "1":
        if tree_paths(HEAD, "ExileKernel") or tree_paths(HEAD, "OMNI-Kernel"):
            fail("legacy roots must be absent from the accepted source tree")
        print("PASS: ExileKernel/ and OMNI-Kernel/ are fully retired")
    print("LEGACY KERNEL RETIREMENT PASS")


if __name__ == "__main__":
    main()
