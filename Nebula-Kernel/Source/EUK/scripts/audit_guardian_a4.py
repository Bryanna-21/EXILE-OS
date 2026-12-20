#!/usr/bin/env python3
"""Exact-scope and safety audit for the dormant GUARDIAN A4 overlay."""
from __future__ import annotations
import pathlib, re, subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
ADDED = {
    "Nebula-Kernel/Source/EUK/src/guardian_a4/mod.rs",
    "Nebula-Kernel/Source/EUK/src/guardian_a4/tests.rs",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a4.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a4.py",
    "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A4_EARLY_BOOT_INITIALIZATION.md",
    ".github/workflows/guardian-a4.yml",
}
MODIFIED = {
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
    ".github/workflows/guardian-a2.yml",
    "Nebula-Kernel/Source/EUK/GUARDIAN_A2_MANIFEST.json",
}
FORBIDDEN = re.compile(
    r"\b(?:unsafe|todo!|unimplemented!|panic!|expect\s*\(|unwrap\s*\(|"
    r"std::|alloc::|Vec\s*<|Box\s*<)")

def fail(message: str) -> None:
    raise SystemExit("GUARDIAN A4 AUDIT FAILED: " + message)

def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=REPO, text=True).strip()

def main() -> None:
    git("fetch", "origin", "main", "--depth=1")
    output = git("diff", "--name-status", "--no-renames", "origin/main...HEAD")
    changed = {}
    for line in output.splitlines():
        fields = line.split("\t")
        if len(fields) != 2 or fields[0] not in {"A", "M"}:
            fail(f"only additive A4 files and scoped audit updates are permitted: {line}")
        changed[fields[1]] = fields[0]
    expected = {**{path: "A" for path in ADDED}, **{path: "M" for path in MODIFIED}}
    if changed != expected:
        fail(f"scope mismatch; missing={sorted(set(expected)-set(changed))}, extra={sorted(set(changed)-set(expected))}, wrong_status={sorted(p for p in set(expected)&set(changed) if expected[p] != changed[p])}")
    source = (ROOT / "src/guardian_a4/mod.rs").read_text(encoding="utf-8")
    if FORBIDDEN.search(source):
        fail("forbidden production construct in A4")
    kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
    if re.search(r"(?m)^\s*(?:pub\s+)?mod\s+guardian_a4\s*;", kernel):
        fail("A4 must remain dormant; kernel.rs cannot be modified")
    if (ROOT / "Cargo.toml").exists() or (REPO / "Cargo.toml").exists():
        fail("Cargo manifests are not permitted")
    print("GUARDIAN A4 audit passed: additive scope, no_std constraints, boot path unchanged")

if __name__ == "__main__":
    main()
