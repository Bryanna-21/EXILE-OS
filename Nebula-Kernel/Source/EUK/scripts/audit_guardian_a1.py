#!/usr/bin/env python3
"""Integrity, scope, and fail-closed audit for the GUARDIAN A1 overlay."""
from __future__ import annotations

import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "GUARDIAN_A1_MANIFEST.json"
KERNEL = ROOT / "src/guardian"


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=ROOT.parents[2], text=True).strip()


def fail(message: str) -> None:
    raise SystemExit("GUARDIAN A1 AUDIT FAILED: " + message)


def main() -> None:
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    entries = manifest.get("files")
    if not isinstance(entries, list) or not entries:
        fail("manifest has no file inventory")

    seen: set[str] = set()
    for entry in entries:
        rel = entry["path"]
        if rel in seen:
            fail(f"duplicate manifest path: {rel}")
        seen.add(rel)
        path = ROOT.parents[2] / rel
        if not path.is_file():
            fail(f"missing file: {rel}")
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        if digest != entry["sha256"] or len(data) != entry["bytes"]:
            fail(f"integrity mismatch: {rel}")

    expected = seen | {"Nebula-Kernel/Source/EUK/GUARDIAN_A1_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/J2_MANIFEST.json"}
    # A PR/push must contain additions only. This rejects accidental edits to
    # Kernel/, kernel.rs, existing missions, or any other repository file.
    try:
        subprocess.run(["git", "fetch", "origin", "main", "--depth=1"],
                       cwd=ROOT.parents[2], check=True, stdout=subprocess.DEVNULL)
        changes = git("diff", "--name-status", "origin/main...HEAD").splitlines()
    except subprocess.CalledProcessError as exc:
        fail(f"cannot compare against origin/main: {exc}")
    changed_status: dict[str, str] = {}
    for line in changes:
        fields = line.split("\t")
        if len(fields) != 2:
            fail(f"malformed change record: {line}")
        changed_status[fields[1]] = fields[0]
    changed = set(changed_status)
    head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or ""
    if head == "main":
        # This workflow also runs after merges to main. origin/main then contains
        # HEAD, so the original delivery-overlay diff is no longer meaningful.
        changed_status = {}
        changed = set()
    elif head.startswith("nebula/"):
        a1_owned = {
            path: status for path, status in changed_status.items()
            if path in expected or path.startswith("Nebula-Kernel/Source/EUK/src/guardian/")
        }
        allowed_staging = {
            "Nebula-Kernel/Source/EUK/GUARDIAN_A1_MANIFEST.json": "M",
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a1.py": "M",
            "Nebula-Kernel/Source/EUK/scripts/audit_j2.py": "M",
            "Nebula-Kernel/Source/EUK/J2_MANIFEST.json": "M",
        }
        # Unrelated Nebula branches may not touch A1-owned files at all.
        # When they do, keep the original narrow allowlist and status checks.
        if any(
            path not in allowed_staging or allowed_staging[path] != status
            for path, status in a1_owned.items()
        ):
            fail(f"Nebula staging changed the A1-owned payload unexpectedly: {a1_owned}")
    else:
        for path, status in changed_status.items():
            if not (status == "A" or (
                status == "M" and path in {
                    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
                    "Nebula-Kernel/Source/EUK/J2_MANIFEST.json",
                }
            )):
                fail(f"non-additive or malformed change: {status}\\t{path}")
        if changed != expected:
            fail(
                "Git diff does not match the overlay inventory; "
                f"missing={sorted(expected - changed)}, unexpected={sorted(changed - expected)}"
            )
    if any(p == "Kernel" or p.startswith("Kernel/") for p in changed):
        fail("protected Kernel/ path changed")
    if "Nebula-Kernel/Source/EUK/src/kernel.rs" in changed:
        fail("default kernel entry/module wiring changed")

    production = sorted(KERNEL.glob("boot/*.rs"))
    if len(production) < 10:
        fail("A1 production source inventory is unexpectedly small")
    forbidden = re.compile(r"\b(?:unsafe|todo!|unimplemented!|panic!|expect\s*\(|unwrap\s*\()")
    for path in production:
        if path.name == "tests.rs":
            continue
        source = path.read_text(encoding="utf-8")
        if forbidden.search(source):
            fail(f"forbidden production construct in {path.relative_to(ROOT.parents[2])}")

    anchor = (KERNEL / "boot/trust_anchor.rs").read_text(encoding="utf-8")
    if not re.search(r"(?m)^\s*#\[cfg\(test\)\]\s+pub\(super\) fn provision\(", anchor):
        fail("trust-anchor constructor must be test-only and boot-module-private")
    if re.search(r"(?m)^\s*pub fn provision\(", anchor):
        fail("public trust-anchor provisioning constructor found")
    signature = (KERNEL / "boot/signature.rs").read_text(encoding="utf-8")
    if "struct FailClosedVerifier" not in signature:
        fail("production fail-closed verifier missing")
    if "MockVerifier" in "\n".join(
        p.read_text(encoding="utf-8") for p in production if p.name != "tests.rs"
    ):
        fail("test verifier leaked into production source")

    kernel_rs = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
    guardian_declarations = list(re.finditer(
        r"(?m)^\s*(?:pub\s+)?mod\s+guardian\s*;", kernel_rs
    ))
    for declaration in guardian_declarations:
        preceding = [
            line.strip() for line in kernel_rs[:declaration.start()].splitlines()
            if line.strip()
        ][-3:]
        if "#[cfg(euk_guardian_f5)]" not in preceding:
            fail("GUARDIAN must remain behind the explicit euk_guardian_f5 opt-in")
    print(f"GUARDIAN A1 audit passed: {len(entries)} hashed files; additions-only; protected paths intact")


if __name__ == "__main__":
    main()
