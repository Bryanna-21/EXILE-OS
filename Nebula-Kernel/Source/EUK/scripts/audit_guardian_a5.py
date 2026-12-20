#!/usr/bin/env python3
"""Exact-scope and safety audit for the dormant GUARDIAN A5 overlay."""
from __future__ import annotations

import os
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
ADDED = {
    "Nebula-Kernel/Source/EUK/src/guardian_a5/mod.rs": "A",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py": "A",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py": "A",
    ".github/workflows/guardian-a5.yml": "A",
}
MODIFIED = {
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_j2.py": "M",
}
EXPECTED = {**ADDED, **MODIFIED}
# Narrow maintenance scope after the original overlay has been merged.
MAINTENANCE_EXPECTED = {
    "Nebula-Kernel/Source/EUK/src/guardian_a5/mod.rs": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py": "M",
    ".github/workflows/guardian-a5.yml": "M",
    ".github/workflows/repairs.yml": "M",
    ".github/workflows/import-euk-i2.yml": "D",
}
TRUST_BINDING_EXPECTED = {
    "Nebula-Kernel/Source/EUK/src/guardian_a5/mod.rs": "M",
    "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py": "M",
}
TRUST_BINDING_WITH_AUDIT_ALLOWLIST_EXPECTED = {
    **TRUST_BINDING_EXPECTED,
    "Nebula-Kernel/Source/EUK/scripts/audit_j1.py": "M",
    "Nebula-Kernel/Source/EUK/scripts/audit_j3.py": "M",
}
FORBIDDEN = re.compile(
    r"\b(?:unsafe|todo!|unimplemented!|panic!|expect\s*\(|unwrap\s*\(|"
    r"std::|alloc::|Vec\s*<|Box\s*<)"
)


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=REPO, text=True).strip()


def fail(message: str) -> None:
    raise SystemExit("GUARDIAN A5 AUDIT FAILED: " + message)


def is_ancestor(ancestor: str, descendant: str) -> bool:
    return subprocess.run(
        ["git", "merge-base", "--is-ancestor", ancestor, descendant],
        cwd=REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    ).returncode == 0


def comparison_base() -> str:
    # A synchronized PR branch carries a two-parent merge from the immutable
    # mainline snapshot. Compare against that merge's first parent, not the
    # older event base, so unrelated mainline commits are not counted as PR
    # changes. The event base must be an ancestor of the first parent, and the
    # merge must be the event's push base, its second parent, or PR base.
    base = os.environ.get("PR_BASE_SHA") or os.environ.get("PUSH_BASE_SHA") or ""
    push_base = os.environ.get("PUSH_BASE_SHA") or ""
    merge = git("rev-list", "--merges", "--first-parent", "-n", "1", "HEAD")
    if merge:
        parents = git("rev-list", "--parents", "-n", "1", merge).split()
        if len(parents) == 3:
            first_parent, second_parent = parents[1], parents[2]
            synchronized = (
                base == first_parent
                or push_base == second_parent
                or (push_base and is_ancestor(merge, push_base))
            )
            if synchronized and base and is_ancestor(base, first_parent):
                return first_parent
    if not base or set(base) == {"0"}:
        try:
            return git("rev-parse", "HEAD^")
        except subprocess.CalledProcessError:
            fail("cannot determine an immutable comparison base for this event")
    present = subprocess.run(
        ["git", "cat-file", "-e", f"{base}^{{commit}}"],
        cwd=REPO, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    if present.returncode != 0:
        subprocess.run(["git", "fetch", "--no-tags", "origin", base], cwd=REPO, check=True)
    return base


def main() -> None:
    base = comparison_base()
    output = git("diff", "--name-status", "--no-renames", base, "HEAD")
    changed = {}
    for line in output.splitlines():
        fields = line.split("\t")
        if len(fields) != 2 or fields[0] not in {"A", "M", "D"}:
            fail(f"only additive A5 files and exact maintenance updates are permitted: {line}")
        changed[fields[1]] = fields[0]
    head = os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or ""
    staging = os.environ.get("NEBULA_SOURCE_STAGING") == "1" and head.startswith("nebula/")
    if head == "main":
        # Once merged, the push workflow compares a consolidated mainline tree
        # against its event base. The delivery overlay is already part of main;
        # retain all production safety checks below without replaying PR scope.
        scope = "merged mainline; production safety checks"
    elif staging:
        a5_owned = {
            path: status for path, status in changed.items()
            if path.startswith("Nebula-Kernel/Source/EUK/src/guardian_a5/")
            or path in {
                "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py",
                "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py",
                ".github/workflows/guardian-a5.yml",
            }
        }
        expected_staging = {
            "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py": "M",
        }
        expected_staging_with_workflow = {
            **expected_staging,
            ".github/workflows/guardian-a5.yml": "M",
        }
        if a5_owned not in (expected_staging, expected_staging_with_workflow):
            fail(
                "Nebula staging changed the A5-owned payload unexpectedly: "
                + repr(a5_owned)
            )
        scope = "Nebula staging overlay; A5 production and tests unchanged"
    elif changed == EXPECTED:
        scope = "original overlay"
    elif changed == MAINTENANCE_EXPECTED:
        scope = "explicit maintenance update"
    elif changed == TRUST_BINDING_EXPECTED:
        scope = "trust-chain binding update"
    elif changed == TRUST_BINDING_WITH_AUDIT_ALLOWLIST_EXPECTED:
        scope = "trust-chain binding plus predecessor audit allowlist update"
    else:
        fail(
            f"scope mismatch against immutable base {base}; "
            f"missing={sorted(set(EXPECTED)-set(changed))}, "
            f"extra={sorted(set(changed)-set(EXPECTED))}, "
            f"maintenance_match={changed == MAINTENANCE_EXPECTED}"
        )

    source = (ROOT / "src/guardian_a5/mod.rs").read_text(encoding="utf-8")
    if FORBIDDEN.search(source):
        fail("forbidden production construct in A5")
    if "MAX_COMPONENTS: usize = 8" not in source:
        fail("component inventory is not statically bounded")
    if "PermitRestrictedRecovery" not in source or "recovery_image_authorized" not in source:
        fail("explicit restricted recovery contract is missing")
    for flag in ("a1_verified", "a3_authorized", "a4_active"):
        if re.search(rf"(?m)^\s*pub\s+{flag}\s*:", source):
            fail(f"trust flag {flag} must not be a public field")
    for needle in ("fn bind_trust_chain", "BootAuthorization", "BootTrustSession",
                   "EarlyBoot", "verify_chain()", "fn judge_chain"):
        if needle not in source:
            fail(f"trust-chain binding is missing: {needle}")
    kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")
    if re.search(r"(?m)^\s*(?:pub\s+)?mod\s+guardian_a5\s*;", kernel):
        fail("A5 must remain dormant; kernel.rs cannot be modified")
    if (ROOT / "Cargo.toml").exists() or (REPO / "Cargo.toml").exists():
        fail("Cargo manifests are not permitted")
    if (REPO / "Kernel").exists() and (REPO / "Kernel").is_symlink():
        fail("unexpected legacy Kernel symlink")
    print(f"GUARDIAN A5 audit passed ({scope}): bounded no_std policy, default boot unchanged")


if __name__ == "__main__":
    main()
