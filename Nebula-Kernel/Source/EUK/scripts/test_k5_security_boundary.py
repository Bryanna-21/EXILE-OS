#!/usr/bin/env python3
"""K5 security-boundary regression audit.

This test deliberately distinguishes policy scaffolding from enforced platform security.
It passes only while the manifest accurately blocks release authorization for capabilities
that do not yet have production cryptographic or durable platform backends.
"""
from pathlib import Path
import json

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]


def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit("K5 security-boundary audit FAILED: " + message)


def main() -> None:
    manifest = json.loads((ROOT / "K5_MANIFEST.json").read_text(encoding="utf-8"))
    auth = (ROOT / "src/k5/boot_auth.rs").read_text(encoding="utf-8")
    keys = (ROOT / "src/k5/key_policy.rs").read_text(encoding="utf-8")
    rollback = (ROOT / "src/k5/rollback_guard.rs").read_text(encoding="utf-8")
    update = (ROOT / "src/k5/update_transaction.rs").read_text(encoding="utf-8")
    crash = (ROOT / "src/k5/crash_storage.rs").read_text(encoding="utf-8")
    loader = (ROOT / "uefi/main.c").read_text(encoding="utf-8")

    require(manifest.get("release_authorized") is False, "release authorization must remain denied")
    policy = manifest.get("release_policy", {})
    require(policy.get("boot_signature_verification") == "not-implemented",
            "a host policy verifier must not be represented as production boot authentication")
    require(policy.get("anti_rollback_enforcement") == "not-implemented",
            "a trait contract must not be represented as durable anti-rollback")
    require(policy.get("hardware_acceptance") == "not-performed",
            "mock firmware/TPM results must not be represented as hardware acceptance")

    require("trait ImageHasher" in auth and "trait SignatureVerifier" in auth,
            "the external cryptographic provider boundary must remain explicit")
    require("trait EnrollmentAuthorizer" in keys and "trait RevocationAuthorizer" in keys,
            "key-policy authorization providers must remain explicit")
    require("DURABLE_BACKEND_IMPLEMENTED: bool = false" in crash,
            "durable crash storage must not be claimed without a platform backend")
    require("ATOMIC_PLATFORM_BACKEND_IMPLEMENTED:bool=false" in update.replace(" ", ""),
            "atomic update storage must not be claimed without a platform backend")

    load = loader.find("load_kernel(file, &img)")
    parse = loader.find("elf_parse(file, file_len, &img)")
    require(parse >= 0 and load > parse, "UEFI loader must retain bounded ELF validation before loading")
    require("authenticate_image" not in loader and "SignatureVerifier" not in loader,
            "do not mistake UEFI ELF structural validation for cryptographic authentication")

    blockers = set(manifest.get("release_blockers", []))
    require(any("Authenticated boot-chain signature verification" in x for x in blockers),
            "authenticated boot must remain an explicit release blocker")
    require(any("Monotonic anti-rollback enforcement" in x for x in blockers),
            "durable anti-rollback must remain an explicit release blocker")
    require(any("Security review and hardware acceptance" in x for x in blockers),
            "security/hardware acceptance must remain an explicit release blocker")

    print("K5 security-boundary audit PASS.")
    print("Confirmed: policy contracts exist; production crypto, durable platform storage and boot integration are not certified.")
    print("Release disposition: BLOCKED (intentionally fail-closed).")


if __name__ == "__main__":
    main()
