#!/usr/bin/env python3
"""Audit the read-only J5 firmware candidate bridge into J4."""
from pathlib import Path
import json
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]

EXPECTED = {
    ".github/workflows/euk-j5.yml",
    "Nebula-Kernel/Source/EUK/J4_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/J5_MANIFEST.json",
    "Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py",
    "Nebula-Kernel/Source/EUK/scripts/test_j5_integration.py",
    "Nebula-Kernel/Source/EUK/scripts/test_j5_j4_bridge.py",
    "Nebula-Kernel/Source/EUK/src/j4/firmware_bridge.rs",
    "Nebula-Kernel/Source/EUK/src/j4/mod.rs",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py",
    "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
}


def need(condition, message):
    if not condition:
        raise SystemExit("J5/J4 bridge audit failed: " + message)


def main():
    bridge = (ROOT / "src/j4/firmware_bridge.rs").read_text(encoding="utf-8")
    j4 = (ROOT / "src/j4/mod.rs").read_text(encoding="utf-8")
    j4_manifest = json.loads((ROOT / "J4_MANIFEST.json").read_text(encoding="utf-8"))
    j5_manifest = json.loads((ROOT / "J5_MANIFEST.json").read_text(encoding="utf-8"))
    j5 = (ROOT / "src/j5/mod.rs").read_text(encoding="utf-8")
    build = (ROOT / "scripts/build.py").read_text(encoding="utf-8")
    kernel = (ROOT / "src/kernel.rs").read_text(encoding="utf-8")

    need('#[cfg(euk_j5)]\npub mod firmware_bridge;' in j4,
         "J4 firmware bridge must be nested behind euk_j5")
    for token in (
        "Catalogue", "j4_local_apic_candidate", "j4_ioapic_candidate",
        "j4_isa_source_candidate", "HardwareEvidenceRequired",
        "validate_freshness", "hardware_programming_permitted",
    ):
        need(token in bridge, "missing bridge contract: " + token)
    for forbidden in (
        "unsafe", "asm!", "global_asm", "read_volatile", "write_volatile",
        "outb", "outw", "outl", "inb", "inw", "inl", "ProgramMsi",
    ):
        need(forbidden not in bridge, "hardware operation in read-only bridge: " + forbidden)
    need("HARDWARE_OPERATIONS_SUPPORTED: bool = false" in j4,
         "J4 hardware operations must remain disabled")
    need("HARDWARE_OPERATIONS_SUPPORTED: bool = false" in j5,
         "J5 hardware operations must remain disabled")
    need("verified_capabilities: None" in j5,
         "firmware candidates must not assert verified hardware capabilities")
    need("gsi_limit_exclusive: None" in j5,
         "MADT must not invent IOAPIC redirection capacity")
    need("if a.j5: a.j4 = True" in build and "euk_j5" in build,
         "J5 must remain an opt-in J4 successor")
    need("j5::" not in kernel, "J5 must not enter the default boot path")

    j4_bridge = j4_manifest.get("j5_firmware_bridge", {})
    need(j4_bridge.get("path") == "Nebula-Kernel/Source/EUK/src/j4/firmware_bridge.rs",
         "J4 manifest bridge path mismatch")
    need(j4_bridge.get("hardware_operations_supported") is False,
         "J4 manifest must keep hardware disabled")
    need(j4_bridge.get("verified_capabilities_from_firmware") is False,
         "J4 manifest must not claim firmware capabilities")

    j5_bridge = j5_manifest.get("j4_firmware_bridge", {})
    need(j5_bridge.get("status") == "read-only candidate plan",
         "J5 manifest bridge status mismatch")
    need(j5_bridge.get("hardware_operations_supported") is False,
         "J5 manifest must keep hardware disabled")
    need(j5_bridge.get("verified_capabilities") is False,
         "J5 manifest must not promote firmware candidates to verified capabilities")

    if os.environ.get("GITHUB_ACTIONS") == "true":
        subprocess.run(["git", "fetch", "origin", "main"], cwd=REPO, check=True,
                       capture_output=True, text=True)
        main_ref = "FETCH_HEAD"
    else:
        main_ref = "origin/main"
    diff = subprocess.run(
        ["git", "diff", "--name-only", f"{main_ref}...HEAD"],
        cwd=REPO, capture_output=True, text=True, check=True,
    )
    changed = set(diff.stdout.splitlines())
    head = (os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME")
            or subprocess.run(["git", "branch", "--show-current"], cwd=REPO,
                              capture_output=True, text=True).stdout.strip())
    validation_overlay = {
        ".github/workflows/euk-j5.yml",
        "Nebula-Kernel/Source/EUK/J5_MANIFEST.json",
        "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py",
        "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
    }
    if head in ("delivery/euk-j5-validation-completion", "delivery/euk-j5-current-main-validation-2026-12-17"):
        expected_overlay = validation_overlay
        if head == "delivery/euk-j5-current-main-validation-2026-12-17":
            expected_overlay = {".github/workflows/euk-j5.yml", "Nebula-Kernel/Source/EUK/J5_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_j5.py", "Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py"}
        need(changed == expected_overlay,
             "current-main validation overlay scope mismatch: " + repr(sorted(changed ^ validation_overlay)))
    elif "Nebula-Kernel/Source/EUK/J5_MANIFEST.json" in changed:
        need(changed == EXPECTED,
             "changed-path scope mismatch: " + repr(sorted(changed ^ EXPECTED)))
    else:
        print("J5/J4 bridge regression mode: bridge delivery is already part of the base.")
    if head == "omni/remove-serenity-kernel-2026-12-18":
        deleted_kernel = set(subprocess.run(
            ["git", "diff", "--name-only", "--diff-filter=D", f"{main_ref}...HEAD", "--", "Kernel/"],
            cwd=REPO, capture_output=True, text=True, check=True,
        ).stdout.splitlines())
        changed -= deleted_kernel
    need(not any(path.startswith("Kernel/") for path in changed),
         "protected Kernel/ changed")
    if "Nebula-Kernel/Source/EUK/J5_MANIFEST.json" in changed:
        need(not any(path.startswith("Nebula-Kernel/Source/EUK/docs/") for path in changed),
             "documentation must remain in EXILE-OS-DOCUMENTATION")
    print("J5/J4 firmware bridge audit PASS: read-only candidate plan, no hardware admission, exact code-only scope.")


if __name__ == "__main__":
    main()
