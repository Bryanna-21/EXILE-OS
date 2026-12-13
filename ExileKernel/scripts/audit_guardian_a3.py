#!/usr/bin/env python3
"""Scope and safety audit for the GUARDIAN A3 opt-in boot authorization bridge."""
from __future__ import annotations

import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parent
EXPECTED = {
    "ExileKernel/src/guardian_a3/mod.rs",
    "ExileKernel/src/guardian_a3/authorization.rs",
    "ExileKernel/src/guardian_a3/tests.rs",
    "ExileKernel/scripts/test_guardian_a3.py",
    "ExileKernel/scripts/audit_guardian_a3.py",
    ".github/workflows/guardian-a3.yml",
}
FORBIDDEN = re.compile(r"\b(?:unsafe|todo!|unimplemented!|panic!|expect\s*\(|unwrap\s*\()")


def fail(message: str) -> None:
    raise SystemExit("GUARDIAN A3 AUDIT FAILED: " + message)


def main() -> None:
    try:
        subprocess.run(
            ["git", "fetch", "origin", "main", "--depth=1"],
            cwd=REPO, check=True, stdout=subprocess.DEVNULL,
        )
        output = subprocess.check_output(
            ["git", "diff", "--name-status", "origin/main...HEAD"],
            cwd=REPO, text=True,
        )
    except subprocess.CalledProcessError as exc:
        fail(f"cannot inspect PR scope: {exc}")
    changed = set()
    for line in output.splitlines():
        fields = line.split("\t")
        if len(fields) != 2 or fields[0] != "A":
            fail(f"only new A3 overlay files are allowed; found {line}")
        changed.add(fields[1])
    if changed != EXPECTED:
        fail(f"scope mismatch; missing={sorted(EXPECTED-changed)}, extra={sorted(changed-EXPECTED)}")

    for rel in (
        "ExileKernel/src/guardian_a3/mod.rs",
        "ExileKernel/src/guardian_a3/authorization.rs",
    ):
        source = (REPO / rel).read_text(encoding="utf-8")
        if FORBIDDEN.search(source):
            fail(f"forbidden construct in production source {rel}")
    kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
    if re.search(r"(?m)^\s*(?:pub\s+)?mod\s+guardian_a3\s*;", kernel):
        fail("A3 must remain opt-in and unactivated in kernel.rs")
    if (REPO / "Cargo.toml").exists() or (ROOT / "Cargo.toml").exists():
        fail("Cargo manifests are not permitted in this overlay")
    print("GUARDIAN A3 audit passed: exact additions-only scope; kernel and boot path unchanged")


if __name__ == "__main__":
    main()
