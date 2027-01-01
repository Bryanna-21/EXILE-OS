#!/usr/bin/env python3
"""Fail-closed source and release-boundary audit for GUARDIAN F7."""
from __future__ import annotations

import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
SRC = ROOT / "src"
REQUIRED_RUNNERS = (
    "test_guardian_a1.py",
    "test_guardian_a2.py",
    "test_guardian_a3.py",
    "test_guardian_a4.py",
    "test_guardian_a5.py",
    "test_guardian_b.py",
    "test_guardian_c.py",
    "test_guardian_d.py",
    "test_guardian_e.py",
    "test_guardian_f.py",
    "test_guardian_f5.py",
    "test_guardian_f6.py",
)

def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=REPO, text=True).strip()

def fail(message: str) -> None:
    raise SystemExit("GUARDIAN F7 RELEASE AUDIT FAILED: " + message)

def main() -> None:
    git("fetch", "--no-tags", "origin", "main")
    changed = set(git("diff", "--name-only", "origin/main...HEAD").splitlines())
    allowed = {
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
        "Nebula-Kernel/Source/EUK/scripts/test_guardian_f6.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f7.py",
        "Nebula-Kernel/Source/EUK/scripts/test_guardian_f7.py",
        ".github/workflows/guardian-f7.yml",
    }
    # Enforce the exact release-gate inventory only when the PR is changing
    # F7's own audit/test/workflow. Downstream subsystem PRs still run the
    # source and release-boundary checks below, but are not misclassified as
    # attempts to deliver the F7 overlay.
    f7_owned = {
        "Nebula-Kernel/Source/EUK/scripts/test_guardian_f7.py",
        ".github/workflows/guardian-f7.yml",
    }
    consolidated_ci = (
        (REPO / ".github" / "workflows" / "pipeline.yml").is_file()
        and (REPO / ".github" / "actions" / "euk" / "action.yml").is_file()
        and not (REPO / ".github" / "workflows" / "guardian-f7.yml").is_file()
    )
    if changed & f7_owned and not consolidated_ci:
        unexpected = sorted(changed - allowed)
        if unexpected:
            fail("unexpected paths: " + ", ".join(unexpected))
        missing = sorted(allowed - changed)
        if missing:
            fail("missing required F7/A5 release-gate paths: " + ", ".join(missing))

    for runner in REQUIRED_RUNNERS:
        if not (ROOT / "scripts" / runner).is_file():
            fail(f"required phase runner is missing: {runner}")

    modules = (
        "guardian", "guardian_a2", "guardian_a3", "guardian_a4", "guardian_a5",
        "guardian_b", "guardian_c", "guardian_d", "guardian_e", "guardian_f",
        "guardian_f5",
    )
    for module in modules:
        directory = SRC / module
        if not directory.is_dir():
            fail(f"required source module is missing: {module}")
        for source in directory.rglob("*.rs"):
            if source.name == "tests.rs" or (module == "guardian_a2" and source.name == "host_adapter.rs"):
                continue
            code = source.read_text(encoding="utf-8")
            # Host-only unit tests may use std/Vec; this audit governs production code.
            code = code.split("#[cfg(test)]", 1)[0]
            code = re.sub(r"//[^\n]*|/\*[\s\S]*?\*/", "", code)
            if re.search(r"\bunsafe\b|\b(?:std|alloc)::", code):
                fail(f"forbidden production construct in {source.relative_to(ROOT)}")

    kernel = (SRC / "kernel.rs").read_text(encoding="utf-8")
    if re.search(r"(?m)^\s*(?:pub\s+)?mod\s+guardian_a5\s*;", kernel):
        fail("A5 must remain dormant until a separately reviewed integration change")
    if "guardian_f7" in kernel:
        fail("F7 is a validation/release gate, not a production kernel module")

    if consolidated_ci:
        workflow = (
            (REPO / ".github/workflows/pipeline.yml").read_text(encoding="utf-8")
            + "\n"
            + (REPO / ".github/actions/euk/action.yml").read_text(encoding="utf-8")
        )
        for runner in REQUIRED_RUNNERS:
            if runner not in workflow:
                fail(f"consolidated EUK action omits required GUARDIAN runner: {runner}")
    else:
        workflow = (REPO / ".github/workflows/guardian-f7.yml").read_text(encoding="utf-8")
    if "permissions:" not in workflow or "contents: read" not in workflow:
        fail("F7 workflow must have read-only repository permissions")
    if "continue-on-error" in workflow or "|| true" in workflow:
        fail("release validation must not mask failed checks")
    print("GUARDIAN F7 release audit passed: complete A1-F6 runner inventory, bounded source scope, no boot activation")

if __name__ == "__main__":
    main()
