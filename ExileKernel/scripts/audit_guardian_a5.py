#!/usr/bin/env python3
"""Exact-scope and safety audit for the dormant GUARDIAN A5 overlay."""
from __future__ import annotations

import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parent
ADDED = {
    "ExileKernel/src/guardian_a5/mod.rs": "A",
    "ExileKernel/scripts/test_guardian_a5.py": "A",
    "ExileKernel/scripts/audit_guardian_a5.py": "A",
    ".github/workflows/guardian-a5.yml": "A",
    "ExileKernel/scripts/audit_guardian_f7.py": "A",
    "ExileKernel/scripts/test_guardian_f7.py": "A",
    ".github/workflows/guardian-f7.yml": "A",
}
MODIFIED = {
    "ExileKernel/scripts/audit_guardian_d.py": "M",
    "ExileKernel/scripts/audit_guardian_b.py": "M",
    "ExileKernel/scripts/audit_guardian_c.py": "M",
    "ExileKernel/scripts/audit_guardian_f6.py": "M",
    "ExileKernel/scripts/test_guardian_f6.py": "M",
}
EXPECTED = {**ADDED, **MODIFIED}
FORBIDDEN = re.compile(
    r"\b(?:unsafe|todo!|unimplemented!|panic!|expect\s*\(|unwrap\s*\(|"
    r"std::|alloc::|Vec\s*<|Box\s*<)"
)


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=REPO, text=True).strip()


def fail(message: str) -> None:
    raise SystemExit("GUARDIAN A5 AUDIT FAILED: " + message)


def main() -> None:
    git("fetch", "origin", "main", "--depth=1")
    changed = {}
    output = git("diff", "--name-status", "--no-renames", "origin/main...HEAD")
    for line in output.splitlines():
        fields = line.split("\t")
        if len(fields) != 2 or fields[0] not in {"A", "M"}:
            fail(f"only additive A5 files and exact audit updates are permitted: {line}")
        changed[fields[1]] = fields[0]
    if changed != EXPECTED:
        fail(
            f"scope mismatch; missing={sorted(set(EXPECTED)-set(changed))}, "
            f"extra={sorted(set(changed)-set(EXPECTED))}"
        )

    source = (ROOT / "src/guardian_a5/mod.rs").read_text(encoding="utf-8")
    if FORBIDDEN.search(source):
        fail("forbidden production construct in A5")
    if "MAX_COMPONENTS: usize = 8" not in source:
        fail("component inventory is not statically bounded")
    if "PermitRestrictedRecovery" not in source or "recovery_image_authorized" not in source:
        fail("explicit restricted recovery contract is missing")
    kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
    if re.search(r"(?m)^\s*(?:pub\s+)?mod\s+guardian_a5\s*;", kernel):
        fail("A5 must remain dormant; kernel.rs cannot be modified")
    if (ROOT / "Cargo.toml").exists() or (REPO / "Cargo.toml").exists():
        fail("Cargo manifests are not permitted")
    if (REPO / "Kernel").exists() and (REPO / "Kernel").is_symlink():
        fail("unexpected legacy Kernel symlink")
    print("GUARDIAN A5 audit passed: exact additive scope, bounded no_std policy, default boot unchanged")


if __name__ == "__main__":
    main()
